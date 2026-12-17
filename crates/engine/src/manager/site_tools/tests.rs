use super::*;
use tempfile::TempDir;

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
        ["prepare", "pause", "scan", "copy", "save", "resume"]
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
            "resume",
            "configure",
            "save"
        ]
    );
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
