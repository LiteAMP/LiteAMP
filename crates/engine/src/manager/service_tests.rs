use super::*;
use std::process::{Command, Stdio};

#[test]
fn snapshot_does_not_consume_last_service_exit() {
    let temp = tempfile::tempdir().unwrap();
    let mut w = Manager::open(temp.path().join("workspace")).unwrap();
    let mut child = Command::new(env::current_exe().unwrap())
        .arg("--help")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child.wait().unwrap();
    let id = w.cfg.selected.clone();
    w.stacks.entry(id).or_default().mysql = Some(DbServer::test_child(child, None));
    assert!(w.snapshot().running_projects.is_empty());
    assert!(!w.running());
    assert!(w.monitor_needed());
    // The second window can also read before the next tick.
    assert!(w.snapshot().running_projects.is_empty());
    assert!(w.poll_services());
    assert!(!w.monitor_needed());
    assert!(!w.poll_services());
}

#[test]
fn editor_checks_the_right_site_even_when_another_is_selected() {
    let temp = tempfile::tempdir().unwrap();
    let mut w = Manager::open(temp.path().join("workspace")).unwrap();
    let mut first = w.cfg.current().clone();
    fs::create_dir_all(w.home.join("projects").join(&first.id).join("mysql/data")).unwrap();
    let mut other = first.clone();
    other.id.clear();
    other.name = "Other".into();
    other.host = "other.localhost".into();
    other.root = temp.path().join("other").to_string_lossy().into_owned();
    fs::create_dir(&other.root).unwrap();
    w.save_project(other).unwrap();
    assert!(!w.snapshot().mysql_initialized);
    assert!(w.project_options(&first.id, "").unwrap().1);
    assert!(w.project_options("unknown", "").is_err());
    first.mariadb = !first.mariadb;
    assert!(w
        .save_project_with_stop(first, true)
        .unwrap_err()
        .contains("data"));
}

#[test]
#[ignore = "requires LITEAMP_HTTPD and LITEAMP_PHP"]
fn failed_edits_and_removals_preserve_live_services() {
    use std::net::{Ipv4Addr, TcpListener};
    let temp = tempfile::tempdir().unwrap();
    let mut w = Manager::open(temp.path().join("workspace")).unwrap();
    let reserve = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let sockets = [reserve(), reserve()];
    let [a, b] = sockets.each_ref().map(|s| s.local_addr().unwrap().port());
    let mut one = w.cfg.current().clone();
    one.port = a;
    one.https = false;
    one.mail = false;
    w.save_project(one.clone()).unwrap();
    let mut two = one.clone();
    two.id.clear();
    two.name = "Other".into();
    two.host = "other.localhost".into();
    two.port = b;
    two.root = temp.path().join("other").to_string_lossy().into_owned();
    fs::create_dir(&two.root).unwrap();
    fs::write(Path::new(&two.root).join("index.php"), "<?php echo 'OK';").unwrap();
    w.save_project(two).unwrap();
    let other = w.cfg.selected.clone();
    drop(sockets);
    for id in [&one.id, &other] {
        w.control_project(id, Action::Start, Some(ServiceId::Apache), None)
            .unwrap();
    }
    fs::create_dir_all(w.home.join("projects").join(&one.id).join("mysql/data")).unwrap();
    let mut invalid = one.clone();
    invalid.mariadb = !invalid.mariadb;
    assert!(w
        .save_project_with_stop(invalid, true)
        .unwrap_err()
        .contains("data"));
    assert!(!w.logs[&one.id]
        .iter()
        .any(|e| e.text.contains("Web server stopped")));
    // Force a real write failure after stopping, in this disposable workspace.
    let path = w.home.join("projects.json");
    fs::rename(&path, w.home.join("original.json")).unwrap();
    fs::create_dir(&path).unwrap();
    let mut changed = one.clone();
    changed.postgresql = !changed.postgresql;
    assert!(w.save_project_with_stop(changed, true).is_err());
    assert_eq!(w.cfg.project(&one.id).unwrap(), &one);
    assert!(w.targets(&one.id).web);
    assert!(w.remove_with_stop(one.id.clone(), true).is_err());
    assert_eq!(
        w.logs[&one.id]
            .iter()
            .filter(|e| e.text.contains("Web server stopped"))
            .count(),
        2
    );
    assert!(!w.logs[&other]
        .iter()
        .any(|e| e.text.contains("Web server stopped")));
    let snapshot = w.snapshot();
    assert_eq!(snapshot.running_projects.len(), 2);
    assert!(snapshot
        .running_projects
        .iter()
        .all(|s| s.web && !s.mysql && !s.postgresql));
    w.stop_all().unwrap();
}
