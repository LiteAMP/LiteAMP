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
#[ignore = "requires Apache with mod_rewrite, mod_headers and PHP"]
fn live_project_rewrites() {
    use crate::RewriteMode;
    use std::fs;
    require_runtimes(&[]);
    let temp = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(temp.path().join("workspace")).unwrap();
    let mut site = manager.cfg.current().clone();
    let root = Path::new(&site.root);
    fs::write(
        root.join("index.php"),
        "<?php echo 'index:', $_SERVER['REQUEST_URI'];",
    )
    .unwrap();
    fs::write(root.join("logo.txt"), "asset").unwrap();
    fs::write(root.join("configuration.php"), "private-value").unwrap();
    fs::write(
        root.join(".htaccess"),
        r#"
Options +FollowSymLinks
Options -Indexes
<IfModule mod_headers.c>
  Header always set X-LiteAMP-Route "cms"
</IfModule>
<FilesMatch "\.svg$">
  Header set X-Content-Type-Options nosniff
</FilesMatch>
<IfModule mod_rewrite.c>
  RewriteEngine On
  RewriteBase /
  RewriteCond %{REQUEST_FILENAME} !-f
  RewriteCond %{REQUEST_FILENAME} !-d
  RewriteRule ^blog/(.+)$ index.php [L]
</IfModule>
"#,
    )
    .unwrap();
    let fetch = |path: &str| {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, site.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        write!(
            stream,
            "GET /{path} HTTP/1.0\r\nHost: preview.localhost:{}\r\nConnection: close\r\n\r\n",
            site.port
        )
        .unwrap();
        let mut s = String::new();
        stream.read_to_string(&mut s).unwrap();
        s
    };
    site.aliases = vec!["preview.localhost".into()];
    site.wildcard = true;
    for mode in [
        RewriteMode::Htaccess,
        RewriteMode::FilesOnly,
        RewriteMode::FrontController,
    ] {
        site.rewrite = mode;
        manager.save_project(site.clone()).unwrap();
        manager.control(Action::Start, None, None).unwrap();
        let request = fetch("blog/news?q=1");
        let log = manager
            .home
            .join("projects")
            .join(&site.id)
            .join("web/error.log");
        assert!(
            request.contains(if mode == RewriteMode::FilesOnly {
                " 404 "
            } else {
                "index:/blog/news?q=1"
            }),
            "{mode:?} {request} {:?}",
            fs::read_to_string(log)
        );
        assert_eq!(
            request.contains("X-LiteAMP-Route: cms"),
            mode == RewriteMode::Htaccess
        );
        assert_eq!(
            fetch("missing").contains(" 404 "),
            mode != RewriteMode::FrontController
        );
        assert!(fetch("logo.txt").ends_with("asset"));
        assert!(fetch("configuration.php").contains(" 403 "));
        assert!(fetch(".htaccess").contains(" 403 "));
        assert!(manager
            .project_host_url(&site.id, Some("preview.localhost"))
            .unwrap()
            .starts_with("http://preview.localhost:"));
        assert!(manager
            .project_host_url(&site.id, Some("other.localhost"))
            .is_err());
        assert!(manager
            .project_host_url(&site.id, Some("red.welcome.localhost"))
            .is_ok());
        // Exercise Joomla's own routing rules when a local distribution is
        // available. Only the scratch site gets a new .htaccess file.
        if mode == RewriteMode::Htaccess {
            if let Some(rules) = std::env::var_os("LITEAMP_JOOMLA_HTACCESS") {
                fs::create_dir(root.join("api")).unwrap();
                fs::write(root.join("api/index.php"), "<?php echo 'api-route';").unwrap();
                fs::write(root.join(".htaccess"), fs::read(rules).unwrap()).unwrap();
                let article = fetch("news/beta");
                assert!(article.ends_with("index:/news/beta"), "{article}");
                assert!(fetch("api/v1/content").ends_with("api-route"));
                assert!(fetch("configuration.php").contains(" 403 "));
            }
        }
        manager.stop_all().unwrap();
    }
}

#[cfg(unix)]
#[test]
#[ignore = "requires Apache, matching PHP CLI and FPM, dynamic calendar.so and xdebug.so"]
fn real_fpm_extension_profile() {
    use crate::{PhpRuntime, XdebugOptions};

    require_runtimes(&[]);
    let root = tempfile::tempdir().unwrap();
    let mut w = Manager::open(root.path().join("private")).unwrap();
    let runtime = PhpRuntime {
        php: w.cfg.settings.php.clone(),
        fpm: w.cfg.settings.fpm.clone(),
    };
    let info = w.php_extensions(&runtime).unwrap();
    assert!(info
        .extensions
        .iter()
        .any(|e| e.name == "calendar" && !e.built_in));
    assert!(info.xdebug_path.is_some(), "Install Xdebug for this CLI");
    let mut project = w.cfg.current().clone();
    project.host.clear();
    let port = project.port;
    std::fs::write(
        Path::new(&project.root).join("index.php"),
        "<?php echo (int)extension_loaded('calendar'), (int)extension_loaded('xdebug');",
    )
    .unwrap();
    w.save_project(project).unwrap();
    w.save_php_extensions(
        &runtime,
        vec!["calendar".into()],
        XdebugOptions {
            enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    w.control(Action::Start, Some(ServiceId::Apache), None)
        .unwrap();
    assert_eq!(request(port, "", &[]), "11");
    w.save_php_extensions(&runtime, vec![], XdebugOptions::default())
        .unwrap();
    assert_eq!(request(port, "", &[]), "00");
    w.stop_all().unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "requires Windows Apache and a legacy thread-safe LITEAMP_PHP (5.6 or 7.x)"]
fn legacy_php_serves_default_and_custom_extensions() {
    use crate::{PhpRuntime, XdebugOptions};
    use std::fs;

    require_runtimes(&[]);
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("legacy test");
    let mut w = Manager::open(home.clone()).unwrap();
    let runtime = PhpRuntime {
        php: w.cfg.settings.php.clone(),
        fpm: String::new(),
    };
    let info = w.php_extensions(&runtime).unwrap();
    assert!(info.version.starts_with("5.6.") || info.version.starts_with("7."));
    assert!(info.extensions.iter().any(|e| e.name == "gd" && e.enabled));
    assert!(!info.extensions.iter().any(|e| e.name == "gd2"));
    let mut settings = w.cfg.settings.clone();
    settings.php_options.opcache = true;
    w.save_settings(settings).unwrap();
    let mut project = w.cfg.current().clone();
    project.host.clear();
    let port = project.port;
    fs::write(
        Path::new(&project.root).join("index.php"),
        r#"<?php
echo PHP_VERSION, '/';
foreach (['gd','mysqli','pdo_mysql','mbstring','zip','curl','openssl','intl','soap'] as $ext)
    echo (int)extension_loaded($ext);
"#,
    )
    .unwrap();
    w.save_project(project).unwrap();
    let log = home
        .join("projects")
        .join(&w.cfg.selected)
        .join("web/error.log");
    w.control(Action::Start, Some(ServiceId::Apache), None)
        .unwrap_or_else(|e| panic!("{}\n{}", e, fs::read_to_string(&log).unwrap_or_default()));
    assert_eq!(
        request(port, "", &[]),
        format!("{}/111111110", info.version)
    );
    let mut selected: Vec<_> = info
        .extensions
        .iter()
        .filter(|e| !e.built_in && e.enabled && e.name != "gd")
        .map(|e| e.name.clone())
        .collect();
    selected.push("soap".to_string());
    w.save_php_extensions(&runtime, selected, XdebugOptions::default())
        .unwrap();
    assert_eq!(
        request(port, "", &[]),
        format!("{}/011111111", info.version)
    );
    w.stop_all().unwrap();
    let plan = w.cfg.extension_plan(&home, &w.cfg.settings).unwrap();
    let cli = home.join("terminal");
    crate::web::terminal_ini(
        Path::new(&runtime.php),
        &cli,
        "test",
        w.cfg.settings.php_options,
        plan.as_ref(),
    )
    .unwrap();
    let (version, modules) =
        crate::extensions::cli_info(Path::new(&runtime.php), Some(&cli.join("php.ini"))).unwrap();
    assert_eq!(version, info.version);
    assert!(!modules.contains("gd") && modules.contains("soap") && modules.contains("mysqli"));
}

#[cfg(windows)]
#[test]
#[ignore = "requires Windows Apache, MySQL, PHP, PHP_ALT (8.2-8.5 TS), Xdebug download and credential store"]
fn real_extension_profiles_and_xdebug_session() {
    use crate::{extensions::DebugStart, PhpRuntime, XdebugOptions};
    use std::{fs, thread, time::Instant};
    require_runtimes(&["LITEAMP_PHP_ALT", "LITEAMP_MYSQLD"]);
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("private");
    let mut w = Manager::open(home.clone()).unwrap();
    let runtime = PhpRuntime {
        php: std::env::var("LITEAMP_PHP_ALT").unwrap(),
        fpm: String::new(),
    };
    let other = PhpRuntime {
        php: w.cfg.settings.php.clone(),
        fpm: String::new(),
    };
    let listeners = [(); 4].map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
    let [first, second, third, mysql] =
        listeners.each_ref().map(|s| s.local_addr().unwrap().port());
    let ide = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    ide.set_nonblocking(true).unwrap();
    let port = ide.local_addr().unwrap().port();
    let mut settings = w.cfg.settings.clone();
    settings.mysql_port = mysql;
    settings.php_options.opcache = true;
    w.save_settings(settings).unwrap();
    let cleanup = TestEntries(w.cfg.selected.clone());
    check_empty(&cleanup.0);
    drop(listeners);
    let mut ids = Vec::new();
    for (i, port) in [first, second, third].into_iter().enumerate() {
        let mut p = w.cfg.current().clone();
        if i != 0 {
            let folder = root.path().join(format!("site{i}"));
            fs::create_dir(&folder).unwrap();
            p.id.clear();
            p.root = folder.to_string_lossy().into_owned();
        }
        p.port = port;
        p.mysql = i == 0;
        p.host.clear();
        p.name = format!("Site {i}");
        p.php_runtime = (i < 2).then(|| runtime.clone());
        fs::write(Path::new(&p.root).join("index.php"),r#"<?php
$step = 42;
echo (int)extension_loaded('soap'), (int)extension_loaded('gd'), (int)extension_loaded('xdebug'), '/', getmypid();
"#).unwrap();
        w.save_project(p).unwrap();
        w.control(Action::Start, None, None).unwrap();
        ids.push(w.cfg.selected.clone());
    }
    let untouched = request(third, "", &[]);
    assert!(untouched.starts_with("010/"));
    let mut info = w.php_extensions(&runtime).unwrap();
    assert_eq!(info.running_sites, ["Site 0", "Site 1"]);
    assert!(info.xdebug_available.is_some());
    assert!(info
        .extensions
        .iter()
        .any(|m| m.name == "json" && m.built_in));
    let defaults: Vec<_> = info
        .extensions
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.name.clone())
        .collect();
    let mut enabled = defaults.clone();
    enabled.retain(|name| name != "gd");
    enabled.push("soap".into());
    info = w.install_xdebug(&runtime).unwrap();
    assert!(info.xdebug_path.is_some());
    let mut options = XdebugOptions {
        enabled: true,
        port,
        ..Default::default()
    };
    w.save_php_extensions(&runtime, enabled.clone(), options.clone())
        .unwrap();
    assert_eq!(w.cfg.selected, ids[2]);
    assert!(w
        .snapshot()
        .running_projects
        .iter()
        .any(|p| p.mysql && p.id == ids[0]));
    let live = request(first, "", &[]);
    assert!(live.starts_with("101/"), "{live}");
    assert!(request(second, "", &[]).starts_with("101/"));
    assert_eq!(request(third, "", &[]), untouched);
    assert!(!w.php_extensions(&other).unwrap().xdebug.enabled);
    assert!(
        ide.accept().is_err(),
        "an ordinary page unexpectedly requested a debug session"
    );
    // Act as a local IDE and check the real DBGp handshake and first step.
    let debug = |url: &'static str| {
        let web = thread::spawn(move || request(first, url, &[]));
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut client = loop {
            if let Ok((client, _)) = ide.accept() {
                break client;
            }
            assert!(Instant::now() < deadline, "Xdebug did not connect");
            thread::sleep(Duration::from_millis(15));
        };
        client.set_nonblocking(false).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let packet = |stream: &mut TcpStream| {
            use std::io::BufRead;
            let mut reader = std::io::BufReader::new(stream);
            let mut bytes = Vec::new();
            reader.read_until(0, &mut bytes).unwrap();
            bytes.clear();
            reader.read_until(0, &mut bytes).unwrap();
            String::from_utf8(bytes).unwrap()
        };
        let init = packet(&mut client);
        assert!(
            init.contains("<init ") && init.contains("index.php"),
            "{init}"
        );
        client.write_all(b"step_into -i 1\0").unwrap();
        assert!(packet(&mut client).contains("status=\"break\""));
        client.write_all(b"detach -i 2\0").unwrap();
        assert!(web.join().unwrap().starts_with("101/"));
    };
    debug("?XDEBUG_TRIGGER=1");
    let bad = root.path().join("invalid.dll");
    fs::write(&bad, b"invalid module").unwrap();
    let invalid = XdebugOptions {
        path: Some(bad.to_string_lossy().into_owned()),
        ..options.clone()
    };
    assert!(w
        .save_php_extensions(&runtime, enabled.clone(), invalid)
        .is_err());
    assert_eq!(
        request(first, "", &[]),
        live,
        "preflight must not restart active sites"
    );
    // Block the final atomic write in this disposable workspace. Both sites
    // must return to their previous extension set after a failed commit.
    let config = home.join("projects.json");
    let backup = home.join("saved.json");
    fs::rename(&config, &backup).unwrap();
    fs::create_dir(&config).unwrap();
    let failure = w
        .save_php_extensions(&runtime, defaults.clone(), XdebugOptions::default())
        .err()
        .expect("a directory cannot be replaced with a settings file");
    fs::remove_dir(&config).unwrap();
    fs::rename(&backup, &config).unwrap();
    assert!(
        failure.contains("Previous PHP settings restored"),
        "{failure}"
    );
    assert!(request(first, "", &[]).starts_with("101/"));
    assert!(request(second, "", &[]).starts_with("101/"));
    assert_eq!(request(third, "", &[]), untouched);
    assert_eq!(w.php_extensions(&runtime).unwrap().xdebug, options);
    options.start = DebugStart::Yes;
    w.save_php_extensions(&runtime, enabled.clone(), options.clone())
        .unwrap();
    debug("");
    w.stop_all().unwrap();
    drop(w);
    let mut reopened = Manager::open(home).unwrap();
    assert_eq!(reopened.php_extensions(&runtime).unwrap().xdebug, options);
    reopened
        .control_project(&ids[0], Action::Start, Some(ServiceId::Apache), None)
        .unwrap();
    debug("");
    reopened
        .save_php_extensions(&runtime, defaults, XdebugOptions::default())
        .unwrap();
    assert!(request(first, "", &[]).starts_with("010/"));
    reopened.stop_all().unwrap();
}

#[test]
#[ignore = "requires Apache, PHP and on Unix PHP-FPM, no installer is executed"]
fn failed_app_update_restores_only_active_services() {
    require_runtimes(&[]);
    let scratch = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(scratch.path().join("workspace")).unwrap();
    let mut project = manager.cfg.current().clone();
    project.host.clear();
    let port = project.port;
    std::fs::write(
        Path::new(&project.root).join("index.php"),
        "<?php echo 'ready';",
    )
    .unwrap();
    manager.save_project(project).unwrap();
    manager
        .control(Action::Start, Some(ServiceId::Apache), None)
        .unwrap();
    assert_eq!(request(port, "", &[]), "ready");
    let error = manager
        .install_app_update(|| {
            assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
            Err("OS declined installation".into())
        })
        .unwrap_err();
    assert_eq!(error, "OS declined installation");
    let state = manager.snapshot();
    assert_eq!(state.running_projects.len(), 1);
    let restored = &state.running_projects[0];
    assert!(restored.web && !restored.mysql && !restored.postgresql);
    assert_eq!(request(port, "", &[]), "ready");
    manager.install_app_update(|| Ok(())).unwrap();
    assert!(!manager.running());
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
