//! Explicit integration tests with actual vendor runtimes.

use crate::{
    db::Engine,
    manager::{Action, Manager, ServiceId},
    vault, LaunchPreferences,
};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    time::Duration,
};
use uuid::Uuid;

const ENGINES: [Engine; 2] = [Engine::MySql, Engine::Postgres];

// Clean up only entries for this freshly generated sample, including on panic.
struct TestEntries(String);
impl Drop for TestEntries {
    fn drop(&mut self) {
        for engine in ENGINES {
            if let Ok(entry) = vault::entry(&self.0, engine) {
                let _ = entry.delete_credential();
            }
        }
    }
}

fn check_empty(id: &str) {
    for engine in ENGINES {
        assert!(matches!(
            vault::entry(id, engine).unwrap().get_password(),
            Err(keyring::Error::NoEntry)
        ));
    }
}

fn request(port: u16, path: &str, data: &[u8]) -> String {
    let timeout = Duration::from_secs(10);
    let addr = (Ipv4Addr::LOCALHOST, port).into();
    let mut stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    stream.set_write_timeout(Some(timeout)).unwrap();
    let method = if data.is_empty() { "GET" } else { "POST" };
    write!(
        stream,
        "{method} /{path} HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        data.len()
    )
    .unwrap();
    stream.write_all(data).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.lines().next().unwrap().contains(" 200 "));
    body.to_owned()
}

// No credentials are embedded in the web root or test command line. They come
// from the manager's keyring, via the body of a loopback-only HTTP request.
const PDO_PROBE: &str = r#"<?php
ini_set('display_errors', '0');
ini_set('log_errors', '0');
$request = json_decode(file_get_contents('php://input'), true);
if (($request['token'] ?? '') !== '@token@') {
    http_response_code(403);
    exit;
}
foreach (['mysql', 'pgsql'] as $engine) {
    $db = $request[$engine];
    $dsn = "$engine:host=127.0.0.1;port={$db['port']};dbname={$db['database']}";
    $pdo = new PDO($dsn, $db['user'], $db['password'], [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
    if ($request['seed']) {
        $pdo->exec('CREATE TABLE stack_test (id INT PRIMARY KEY)');
        $pdo->exec('INSERT INTO stack_test VALUES (42)');
    }
    echo $engine, '=', $pdo->query('SELECT id FROM stack_test')->fetchColumn(), "\n";
}
"#;

fn require_runtimes(extra: &[&str]) {
    for name in ["LITEAMP_HTTPD", "LITEAMP_PHP"]
        .into_iter()
        .chain(cfg!(unix).then_some("LITEAMP_FPM"))
        .chain(extra.iter().copied())
    {
        let path = std::env::var_os(name).unwrap_or_else(|| panic!("Set {name}"));
        assert!(
            Path::new(&path).is_absolute() && Path::new(&path).is_file(),
            "Invalid {name}"
        );
    }
}

#[test]
#[ignore = "requires explicit Apache, PHP and on Unix PHP-FPM paths"]
fn launch_runs_only_the_selected_site_and_accepts_live_preference_changes() {
    require_runtimes(&[]);
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().join("workspace");
    let mut manager = Manager::open(home.clone()).unwrap();
    let mut settings = manager.cfg.settings.clone();
    // Selecting the other project or enabling either DB would fail preflight.
    settings.mysqld.clear();
    settings.postgres.clear();
    manager.save_settings(settings).unwrap();
    let mut welcome = manager.cfg.current().clone();
    welcome.mysql = true;
    welcome.postgresql = true;
    manager.save_project(welcome.clone()).unwrap();

    let listeners = [(); 2].map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
    let [http, smtp] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
    let site = scratch.path().join("second");
    std::fs::create_dir(&site).unwrap();
    std::fs::write(site.join("index.php"), "<?php echo 6 * 7;").unwrap();
    let mut project = welcome.clone();
    project.id.clear();
    project.name = "Second".into();
    project.host.clear();
    project.root = site.to_str().unwrap().into();
    project.port = http;
    project.mail = true;
    project.mail_port = smtp;
    project.mysql = false;
    project.postgresql = false;
    manager.save_project(project).unwrap();
    let selected = manager.cfg.current().clone();
    let mut launch = LaunchPreferences {
        start_services: true,
        ..Default::default()
    };
    manager.save_launch(launch).unwrap();
    drop(manager);
    drop(listeners);

    let mut manager = Manager::open(home.clone()).unwrap();
    assert!(!manager.running());
    manager.start_on_launch().unwrap();
    let state = manager.snapshot();
    assert!(state.launch_error.is_none());
    assert_eq!(state.selected, selected.id);
    assert!(state.mail_running);
    for service in state.services {
        assert_eq!(
            service.running,
            matches!(service.id, ServiceId::Apache | ServiceId::Php)
        );
    }
    assert_eq!(request(http, "", &[]), "42");
    assert!(!home.join("projects").join(&welcome.id).exists());

    launch.start_in_tray = true;
    launch.close_to_tray = true;
    manager.save_launch(launch).unwrap();
    assert_eq!(manager.snapshot().launch, launch);
    assert!(manager.snapshot().mail_running);
    assert_eq!(request(http, "", &[]), "42");
    manager.control(Action::Stop, None, None).unwrap();
    manager.start_on_launch().unwrap();
    assert!(!manager.running());
    drop(manager);

    // A failed automatic start can be retried manually without changing ports.
    let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, http)).unwrap();
    let mut manager = Manager::open(home).unwrap();
    assert_eq!(manager.launch_preferences(), launch);
    assert!(manager.start_on_launch().is_err());
    assert!(manager.snapshot().launch_error.is_some());
    drop(busy);
    manager.control(Action::Start, None, None).unwrap();
    assert!(manager.snapshot().launch_error.is_none());
    assert_eq!(manager.cfg.current(), &selected);
    assert_eq!(request(http, "", &[]), "42");
    manager.control(Action::Stop, None, None).unwrap();
    assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, smtp)).is_ok());
}

#[test]
#[ignore = "requires explicit runtime paths, PDO drivers and an unlocked OS credential store"]
fn php_persists_data_in_both_databases() {
    require_runtimes(&["LITEAMP_MYSQLD", "LITEAMP_POSTGRES"]);
    let home = tempfile::Builder::new()
        .prefix("LiteAMP stack ")
        .tempdir()
        .unwrap();
    let mut manager = Manager::open(home.path().to_owned()).unwrap();
    let mut project = manager.cfg.current().clone();
    check_empty(&project.id);
    let entries = TestEntries(project.id.clone());
    let listeners = [(); 3].map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
    let [http, mysql, pg] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
    let mut settings = manager.cfg.settings.clone();
    settings.mysql_port = mysql;
    settings.postgres_port = pg;
    manager.save_settings(settings).unwrap();
    project.mysql = true;
    project.postgresql = true;
    project.port = http;
    manager.save_project(project.clone()).unwrap();
    let token = Uuid::new_v4().simple().to_string();
    let path = format!("{}.php", Uuid::new_v4().simple());
    std::fs::write(
        Path::new(&project.root).join(&path),
        PDO_PROBE.replace("@token@", &token),
    )
    .unwrap();
    drop(listeners);

    for action in [Action::Start, Action::Restart] {
        manager.control(action, None, None).unwrap();
        let snapshot = manager.snapshot();
        assert!(snapshot
            .services
            .iter()
            .all(|s| s.running && s.issue.is_none()));
        let welcome = request(http, "", &[]);
        assert!(welcome.contains("LiteAMP") && !welcome.contains("<?"));
        let mysql = manager.credentials(ServiceId::Mysql).unwrap();
        let pg = manager.credentials(ServiceId::Postgresql).unwrap();
        let visible = serde_json::to_string(&snapshot).unwrap();
        for secret in [&mysql.password, &pg.password] {
            assert!(!visible.contains(secret));
        }
        let payload = serde_json::to_vec(&serde_json::json!({
            "seed": action == Action::Start, "token": token, "mysql": mysql, "pgsql": pg
        }))
        .unwrap();
        assert!(request(http, &path, &payload) == "mysql=42\npgsql=42\n");
    }
    manager
        .save_launch(LaunchPreferences {
            start_services: true,
            start_in_tray: true,
            close_to_tray: true,
        })
        .unwrap();
    manager.control(Action::Stop, None, None).unwrap();
    drop(manager);

    let mut manager = Manager::open(home.path().to_owned()).unwrap();
    manager.start_on_launch().unwrap();
    let payload = serde_json::to_vec(&serde_json::json!({
        "seed": false, "token": token,
        "mysql": manager.credentials(ServiceId::Mysql).unwrap(),
        "pgsql": manager.credentials(ServiceId::Postgresql).unwrap()
    }))
    .unwrap();
    assert!(request(http, &path, &payload) == "mysql=42\npgsql=42\n");
    manager.control(Action::Stop, None, None).unwrap();
    assert!(!manager.running());
    for port in [http, mysql, pg] {
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }
    drop(entries);
    check_empty(&project.id);
}
