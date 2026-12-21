use super::*;
use tempfile::TempDir;

mod recovery;

fn project() -> (TempDir, Manager, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = Manager::open(tmp.path().join("private")).unwrap();
    let root = tmp.path().join("site");
    fs::create_dir_all(root.join("uploads/empty")).unwrap();
    fs::write(root.join(".htaccess"), "hello").unwrap();
    fs::write(root.join("uploads/logo.png"), [0, 255]).unwrap();
    let mut p = w.cfg.current().clone();
    p.id.clear();
    p.name = "Website".into();
    p.root = root.display().to_string();
    p.host = "site.localhost".into();
    p.aliases = vec!["demo.localhost".into()];
    p.wildcard = true;
    w.save_project(p).unwrap();
    (tmp, w, root)
}

#[test]
fn site_progress_reports_real_totals_and_distinguishes_safety_copies() {
    let (tmp, mut w, root) = project();
    let events = std::sync::Mutex::new(Vec::new());
    let report = |event: SiteProgress| events.lock().unwrap().push(event);
    let phases = || {
        let mut result = events
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.phase)
            .collect::<Vec<_>>();
        result.dedup();
        result
    };
    w.site_snapshot_with_progress("Checkpoint", &report)
        .unwrap();
    assert_eq!(
        phases(),
        ["prepare", "pause", "scan", "copy", "recheck", "save", "resume"]
    );
    {
        let observed = events.lock().unwrap();
        let mut copy = observed.iter().filter(|e| e.phase == "copy");
        let first = copy.next().unwrap();
        assert_eq!(
            (
                first.files,
                first.total_files,
                first.bytes,
                first.total_bytes
            ),
            (0, 2, 0, 7)
        );
        let last = copy.next_back().unwrap();
        assert_eq!((last.files, last.bytes), (2, 7));
        let payload = serde_json::to_value(last).unwrap();
        assert_eq!(payload["totalFiles"], 2);
        assert_eq!(payload["totalBytes"], 7);
        let messages = serde_json::to_string(&*observed).unwrap();
        assert!(!messages.contains("logo.png") && !messages.contains(".htaccess"));
    }
    events.lock().unwrap().clear();
    fs::write(root.join("extra.txt"), "later").unwrap();
    let id = w.site_snapshots().unwrap().pop().unwrap().id;
    w.site_restore_with_progress(&id, &report).unwrap();
    let values = phases();
    assert!(values.contains(&"verify") && values.contains(&"safety"));
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| e.phase == "safety" && e.total_files == 3 && e.bytes == 12));
    events.lock().unwrap().clear();
    w.clone_site_with_progress(
        "Copy",
        tmp.path().to_str().unwrap(),
        "copy",
        "copy.localhost",
        &report,
    )
    .unwrap();
    assert_eq!(
        phases(),
        [
            "prepare",
            "pause",
            "scan",
            "copy",
            "recheck",
            "resume",
            "configure",
            "save"
        ]
    );
}

#[test]
fn restore_reads_version_one_snapshots_with_inline_file_hashing() {
    use sha2::{Digest, Sha256};
    let (_tmp, mut w, root) = project();
    fs::remove_dir_all(root.join("uploads")).unwrap();
    w.site_snapshot("Original").unwrap();
    let id = w.site_snapshots().unwrap().pop().unwrap().id;
    let path = w.site_dir().unwrap().join(&id).join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // Version 1 fed each file's raw bytes directly into the directory hash.
    let mut hash = Sha256::new();
    hash.update(b"D");
    hash.update(9u64.to_le_bytes());
    hash.update(b".htaccessF");
    hash.update(5u64.to_le_bytes());
    hash.update(b"helloE");
    manifest["version"] = 1.into();
    manifest["tree"]["digest"] = format!("{:x}", hash.finalize()).into();
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    fs::write(root.join(".htaccess"), "after").unwrap();
    w.site_restore(&id).unwrap();
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"hello");
}

#[test]
fn snapshot_uses_the_stable_copy_when_inventory_totals_change() {
    let (_tmp, mut w, root) = project();
    let config = root.join(".htaccess");
    let changed = std::sync::atomic::AtomicBool::new(false);
    w.site_snapshot_with_progress("Editing", &|event| {
        if event.phase == "copy" && !changed.swap(true, std::sync::atomic::Ordering::Relaxed) {
            // Saved after counting but before the first file is copied.
            fs::write(&config, "new settings").unwrap();
        }
    })
    .unwrap();
    let saved = w.site_snapshots().unwrap().pop().unwrap();
    assert_eq!((saved.files, saved.size), (2, 14));
    fs::write(&config, "after").unwrap();
    w.site_restore(&saved.id).unwrap();
    assert_eq!(fs::read_to_string(config).unwrap(), "new settings");
}

#[test]
fn snapshot_rechecks_files_already_copied_and_tracks_additions_and_deletions() {
    let (_tmp, mut w, root) = project();
    let changed = std::sync::atomic::AtomicBool::new(false);
    w.site_snapshot_with_progress("During edits", &|event| {
        if event.phase == "recheck" && !changed.swap(true, std::sync::atomic::Ordering::Relaxed) {
            fs::write(root.join(".htaccess"), "updated").unwrap();
            fs::remove_dir_all(root.join("uploads")).unwrap();
            fs::create_dir(root.join("assets")).unwrap();
            fs::write(root.join("assets/new"), "test").unwrap();
        }
    })
    .unwrap();
    let saved = w.site_snapshots().unwrap().pop().unwrap();
    assert_eq!((saved.files, saved.size), (2, 11));
    fs::write(root.join(".htaccess"), "after").unwrap();
    w.site_restore(&saved.id).unwrap();
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"updated");
    assert_eq!(fs::read(root.join("assets/new")).unwrap(), b"test");
    assert!(!root.join("uploads").exists());
}

#[test]
fn repeated_changes_abort_without_publishing_a_partial_snapshot() {
    let (_tmp, mut w, root) = project();
    let error = w
        .site_snapshot_with_progress("Busy", &|event| {
            if event.phase == "recheck" && event.files == 0 {
                fs::write(root.join(".htaccess"), vec![1; event.total_bytes as usize]).unwrap();
            }
        })
        .unwrap_err();
    assert!(error.contains(".htaccess") && !error.contains(root.to_str().unwrap()));
    assert!(w.site_snapshots().unwrap().is_empty());
    assert_eq!(fs::read_dir(w.site_dir().unwrap()).unwrap().count(), 0);
}

#[test]
fn snapshot_restore_rejects_added_files_without_touching_the_live_site() {
    let (_tmp, mut w, root) = project();
    w.site_snapshot("Snapshot").unwrap();
    let saved = w.site_snapshots().unwrap().pop().unwrap();
    let files = w.site_dir().unwrap().join(&saved.id).join("files");
    fs::write(files.join("unexpected.php"), "changed").unwrap();
    fs::write(root.join(".htaccess"), "current").unwrap();
    assert_eq!(w.site_restore(&saved.id).unwrap_err(), MISMATCH);
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"current");
    assert!(!root.join("unexpected.php").exists());
}

#[test]
fn site_restore_verifies_and_saves_the_previous_state() {
    let (_tmp, mut w, root) = project();
    assert!(w.site_snapshot(" ").is_err());
    w.site_snapshot("First").unwrap();
    let first = w.site_snapshots().unwrap().pop().unwrap();
    assert_eq!((first.files, first.size), (2, 7));
    let changed = root.join("new.txt");
    fs::write(&changed, "new").unwrap();
    fs::write(root.join(".htaccess"), "changed").unwrap();
    fs::remove_dir(root.join("uploads/empty")).unwrap();
    w.site_restore(&first.id).unwrap();
    assert!(root.join("uploads/empty").is_dir());
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"hello");
    assert!(!changed.exists());
    let safety = w
        .site_snapshots()
        .unwrap()
        .into_iter()
        .find(|s| s.id != first.id)
        .unwrap();
    w.site_restore(&safety.id).unwrap();
    assert!(changed.exists());
    fs::write(
        w.site_dir()
            .unwrap()
            .join(&first.id)
            .join("files/.htaccess"),
        "wrong",
    )
    .unwrap();
    assert!(w.site_restore(&first.id).is_err());
    assert!(changed.exists());
    assert_eq!(w.site_snapshots().unwrap().len(), 3);
    assert!(w.site_delete_snapshot("../").is_err());
    let bad = w.site_dir().unwrap().join(key());
    fs::create_dir(&bad).unwrap();
    fs::write(bad.join("manifest.json"), "{").unwrap();
    assert_eq!(w.site_snapshots().unwrap().len(), 3);
    w.site_delete_snapshot(&first.id).unwrap();
    assert_eq!(w.site_snapshots().unwrap().len(), 2);
}

#[test]
fn independent_clone_never_adopts_an_existing_folder() {
    let (tmp, mut w, root) = project();
    let parent = tmp.path().to_str().unwrap();
    let original = w.cfg.current().clone();
    for (base, folder) in [
        (parent, "../test"),
        (parent, "site"),
        (root.to_str().unwrap(), "copy"),
        (parent, "private"),
    ] {
        assert!(w
            .clone_site("Copy", base, folder, "copy.localhost")
            .is_err());
        assert_eq!(w.cfg.current(), &original);
    }
    assert!(w
        .clone_site("Copy", parent, "copy", "x.site.localhost")
        .is_err());
    assert!(w.require_current_project("stale").is_err());
    w.clone_site("Copy", parent, "copy", "copy.localhost")
        .unwrap();
    let p = w.cfg.current();
    assert_ne!(p.port, original.port);
    assert_ne!(p.id, original.id);
    assert!(!p.wildcard && p.aliases.is_empty());
    assert!(!w.running());
    assert!(w.site_snapshots().unwrap().is_empty());
    assert_eq!(
        fs::read(tmp.path().join("copy/uploads/logo.png")).unwrap(),
        [0, 255]
    );
    fs::write(tmp.path().join("copy/.htaccess"), "changed").unwrap();
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"hello");
}

#[test]
fn reject_links_and_leave_no_partial_snapshot() {
    let (_tmp, mut w, root) = project();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&w.home, root.join("link")).unwrap();
    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(&w.home, root.join("link")).is_err() {
        return;
    }
    assert!(w.site_snapshot("Unsafe").is_err());
    assert!(w.site_snapshots().unwrap().is_empty());
}

#[test]
#[ignore = "requires MariaDB, PostgreSQL and an unlocked credential store"]
fn two_database_clone_restore_and_rollback() {
    use crate::Action;
    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for engine in [Engine::MySql, Engine::Postgres] {
                if let Ok(entry) = vault::entry(&self.0, engine) {
                    let _ = entry.delete_credential();
                }
            }
        }
    }
    let (tmp, mut w, root) = project();
    let mut p = w.cfg.current().clone();
    p.mariadb = true;
    p.mysql = true;
    p.postgresql = true;
    w.assign_clone_ports(&mut p).unwrap();
    w.cfg.settings.mariadbd = std::env::var("LITEAMP_MARIADBD").unwrap();
    w.cfg.settings.postgres = std::env::var("LITEAMP_POSTGRES").unwrap();
    w.save_project(p.clone()).unwrap();
    let _original = Cleanup(p.id.clone());
    let check = |w: &mut Manager, expected: &str| {
        for db in [MYSQL, POSTGRES] {
            assert_eq!(
                w.db_query(db, "SELECT n FROM numbers").unwrap().rows[0][0].as_deref(),
                Some(expected)
            );
        }
    };
    for db in [MYSQL, POSTGRES] {
        w.control(Action::Start, Some(db), None).unwrap();
        w.db_query(db, "CREATE TABLE numbers (n INT)").unwrap();
        w.db_query(db, "INSERT INTO numbers VALUES (1)").unwrap();
    }
    w.stop_all().unwrap();
    w.remove(p.id.clone()).unwrap();
    let (saved, initialized) = w.project_options("", &p.root).unwrap();
    assert!(initialized);
    assert_eq!(saved.as_ref(), Some(&p));
    w.save_project(saved.unwrap()).unwrap();
    assert_eq!(w.cfg.current(), &p);
    p.postgresql = false;
    w.save_project(p.clone()).unwrap();
    w.site_snapshot("Both").unwrap();
    assert!(!w.running());
    assert_eq!(w.cfg.current(), &p);
    let snapshot = w.site_snapshots().unwrap().pop().unwrap();
    assert_eq!(snapshot.databases, ["MariaDB", "PostgreSQL"]);
    w.clone_site(
        "Second",
        tmp.path().to_str().unwrap(),
        "second",
        "second.localhost",
    )
    .unwrap();
    let _copy = Cleanup(w.cfg.selected.clone());
    assert!(!w.running());
    w.start_targets(&_copy.0, targets(&[MYSQL, POSTGRES]), None)
        .unwrap();
    check(&mut w, "1");
    w.select(p.id.clone()).unwrap();
    w.start_targets(&p.id, targets(&[MYSQL, POSTGRES]), None)
        .unwrap();
    for db in [MYSQL, POSTGRES] {
        w.db_query(db, "UPDATE numbers SET n = 2").unwrap();
    }
    fs::write(root.join(".htaccess"), "second").unwrap();
    // Exercise recovery after one database has already been replaced.
    // A valid digest does not guarantee SQL compatibility.
    let dir = w.site_dir().unwrap();
    let path = dir.join(&snapshot.id);
    let mut m = w.site_manifest(&dir, &snapshot.id).unwrap();
    let pg = sql(&path, POSTGRES);
    let dump = fs::read(&pg).unwrap();
    let meta = path.join("manifest.json");
    let original_meta = fs::read(&meta).unwrap();
    fs::write(&pg, "BROKEN SQL;").unwrap();
    m.dumps[1].1 = files::checked_sql(&pg, &|_, _| {}).unwrap();
    fs::write(&meta, serde_json::to_vec(&m).unwrap()).unwrap();
    let reason = w.site_restore(&snapshot.id).unwrap_err();
    assert!(reason.contains("previous site was restored"), "{reason}");
    check(&mut w, "2");
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"second");
    fs::write(&pg, dump).unwrap();
    fs::write(&meta, original_meta).unwrap();
    w.site_restore(&snapshot.id).unwrap();
    check(&mut w, "1");
    assert!(w.targets(&_copy.0).pg && w.targets(&_copy.0).mysql);
    assert_eq!(fs::read(root.join(".htaccess")).unwrap(), b"hello");
    w.stop_all().unwrap();
}
