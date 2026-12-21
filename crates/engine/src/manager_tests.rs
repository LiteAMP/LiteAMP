//! Workspace tests never launch services or open the system credential store.
use crate::{Action, LaunchPreferences, Manager, Project, ServiceId};
use std::{
    fs,
    net::{Ipv4Addr, TcpListener},
    path::Path,
};

fn workspace() -> (tempfile::TempDir, Manager) {
    let scratch = tempfile::tempdir().unwrap();
    let manager = Manager::open(scratch.path().join("workspace")).unwrap();
    (scratch, manager)
}

fn project(manager: &Manager) -> Project {
    let root = manager.home.parent().unwrap().join("My site/public");
    fs::create_dir_all(&root).unwrap();
    Project {
        php_runtime: None,
        mysql_port: None,
        postgres_port: None,
        template: None,
        admin_user: String::new(),
        id: String::new(),
        name: "  Test site  ".into(),
        root: root.to_str().unwrap().to_owned(),
        port: manager.cfg.alternative(&mut Default::default()).unwrap(),
        host: "".into(),
        aliases: vec![],
        wildcard: false,
        rewrite: Default::default(),
        https: false,
        https_port: 8443,
        mail: false,
        mail_port: 1025,
        mysql: true,
        mariadb: false,
        postgresql: true,
        pinned: true,
    }
}

#[test]
fn project_mariadb_switch_preserves_existing_data() {
    let (_scratch, mut manager) = workspace();
    let mut p = project(&manager);
    p.mariadb = true;
    let mut settings = manager.cfg.settings.clone();
    settings.mysqld = "mysql".into();
    settings.mariadbd = "mariadb".into();
    assert_eq!(p.settings(&settings).mysqld, "mariadb");
    assert_eq!(settings.mysqld, "mysql");
    manager.save_project(p).unwrap();
    let mut saved = manager.cfg.current().clone();
    let data = manager
        .home
        .join("projects")
        .join(&saved.id)
        .join("mysql/data");
    fs::create_dir_all(&data).unwrap();
    saved.mariadb = false;
    assert!(manager.save_project(saved).unwrap_err().contains("MariaDB"));
    assert!(manager.cfg.current().mariadb);
}

#[test]
fn project_pins_and_ports_survive_default_changes_and_missing_binaries() {
    let (_scratch, mut manager) = workspace();
    let mut p = project(&manager);
    let home = manager.home.clone();
    let welcome = manager.cfg.selected.clone();
    let dir = home.join("pinned/8.4.1");
    fs::create_dir_all(&dir).unwrap();
    let php = dir.join("php");
    fs::write(&php, b"").unwrap();
    let path = php.to_string_lossy().into_owned();
    p.php_runtime = Some(crate::PhpRuntime {
        php: path.clone(),
        fpm: path.clone(),
    });
    p.mysql_port = Some(13902);
    p.postgres_port = Some(15902);
    manager.save_project(p).unwrap();
    let mut defaults = manager.cfg.settings.clone();
    defaults.php = std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    manager.save_settings(defaults.clone()).unwrap();
    let snapshot = manager.snapshot();
    assert_eq!(snapshot.settings, defaults);
    assert_eq!(snapshot.services[1].version, "8.4.1");
    assert_eq!(snapshot.services[2].port, Some(13902));
    assert_eq!(snapshot.services[3].port, Some(15902));
    assert!(snapshot.running_projects.is_empty());
    let selected = snapshot.selected;
    manager.select(welcome).unwrap();
    assert_eq!(
        manager.snapshot().services[2].port,
        Some(defaults.mysql_port)
    );
    assert!(manager
        .control_project("missing", Action::Start, None, None)
        .is_err());
    drop(manager);
    fs::remove_file(php).unwrap();
    let mut reopened = Manager::open(home).unwrap();
    reopened.select(selected).unwrap();
    assert!(reopened.snapshot().services[1].missing);
    assert!(reopened
        .control(Action::Start, None, None)
        .unwrap_err()
        .contains("PHP"));
    assert_eq!(
        reopened.cfg.current().php_runtime.as_ref().unwrap().php,
        path
    );
    assert!(!reopened.running());
}

#[test]
fn beta_3_workspace_survives_upgrade_and_first_save() {
    use serde_json::{json, Value};

    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().join("workspace");
    let sites = scratch.path().join("Dev sites");
    let joomla = "a31748f4ce33432eb88c34e8febee501";
    let blog = "a31748f4ce33432eb88c34e8febee502";
    let data = home.join("projects").join(joomla);
    let php = home.join("runtimes/php/8.4.1/php");
    let fpm = php.with_file_name("php-fpm");
    let default_php = home.join("runtimes/php/8.5.1/php");
    let default_fpm = default_php.with_file_name("php-fpm");
    let files = [
        (php.clone(), b"PHP runtime".as_slice()),
        (fpm.clone(), b"FPM runtime"),
        (default_php.clone(), b"Default PHP runtime"),
        (default_fpm.clone(), b"Default FPM runtime"),
        (sites.join("Joomla/configuration.php"), b"<?php // 13308"),
        (sites.join("Blog/wp-config.php"), b"<?php // 13306"),
        (data.join("mysql/data/ibdata1"), b"\0MySQL\xff"),
        (
            data.join("postgresql/data/base/1/1234"),
            b"\0PostgreSQL\xff",
        ),
    ];
    for (path, bytes) in &files {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    // Keep beta.3's on-disk field names independent of today's Config serializer.
    let mut expected = json!({
        "discoveryRoot": sites,
        "phpExtensions": {
            (crate::extensions::key(&php.to_string_lossy())): {
                "enabled": ["curl", "mysqli"], "branch": "8.4", "build": "",
                "xdebug": { "enabled": true, "port": 9004, "start": "trigger", "path": null }
            }
        },
        "projects": [{
            "id": joomla, "name": "Joomla", "root": sites.join("Joomla"),
            "template": "joomla", "adminUser": "editor", "pinned": true,
            "host": "site.localhost", "aliases": ["preview.localhost"], "wildcard": true,
            "port": 8080, "https": true, "httpsPort": 8443, "rewrite": "htaccess",
            "mail": true, "mailPort": 1026, "mysql": true, "mariadb": false, "postgresql": true,
            "phpRuntime": { "php": php, "fpm": fpm }, "mysqlPort": 13308, "postgresPort": 15434
        }, {
            "id": blog, "name": "Blog", "root": sites.join("Blog"),
            "template": "wordpress", "adminUser": "writer", "pinned": false,
            "host": "blog.localhost", "aliases": [], "wildcard": false,
            "port": 8080, "https": false, "httpsPort": 8443, "rewrite": "inherit",
            "mail": false, "mailPort": 1025, "mysql": true, "mariadb": true, "postgresql": false
        }],
        "selected": joomla,
        "settings": {
            "httpd": "", "php": default_php, "fpm": default_fpm,
            "mysqld": "", "mariadbd": "", "postgres": "",
            "mysqlPort": 13306, "postgresPort": 15432,
            "apacheOptions": { "timeoutSec": 90, "keepAlive": true, "keepAliveTimeoutSec": 5,
                "maxKeepAliveRequests": 100, "logLevel": "info", "frontController": true },
            "phpOptions": { "debug": true, "memoryMb": 512, "uploadMb": 64, "postMb": 80,
                "maxExecutionSec": 90, "maxInputSec": 60, "maxInputVars": 2000,
                "maxFileUploads": 20, "opcache": false },
            "mysqlOptions": { "maxConnections": 48, "bufferPoolMb": 64, "maxPacketMb": 64,
                "waitTimeoutSec": 28800, "slowQueryLog": true, "longQueryMs": 500 },
            "postgresOptions": { "maxConnections": 40, "sharedBuffersMb": 32, "workMemMb": 4,
                "maintenanceWorkMemMb": 64, "statementTimeoutMs": 5000, "slowQueryMs": -1 }
        },
        "launch": { "startServices": false, "startInTray": true, "closeToTray": true },
        "archived": []
    });
    let file = home.join("projects.json");
    let before = serde_json::to_vec(&expected).unwrap();
    fs::write(&file, &before).unwrap();
    let mut manager = Manager::open(home.clone()).unwrap();
    let snapshot = manager.snapshot();
    assert_eq!(snapshot.selected, joomla);
    assert!(snapshot.mysql_initialized && snapshot.running_projects.is_empty());
    assert_eq!(snapshot.services[1].version, "8.4.1");
    assert_eq!(snapshot.services[2].port, Some(13308));
    assert_eq!(snapshot.services[3].port, Some(15434));
    assert_eq!(
        serde_json::to_value(snapshot.launch).unwrap(),
        expected["launch"]
    );
    assert_eq!(fs::read(&file).unwrap(), before);

    // Changing selection persists the full workspace. Only that field should change.
    manager.select(blog.into()).unwrap();
    drop(manager);
    expected["selected"] = json!(blog);
    let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved, expected);
    let snapshot = Manager::open(home).unwrap().snapshot();
    assert_eq!(snapshot.selected, blog);
    assert_eq!(snapshot.services[1].version, "8.5.1");
    assert_eq!(snapshot.services[2].port, Some(13306));
    assert_eq!(snapshot.services[3].port, Some(15432));
    for (path, bytes) in files {
        assert_eq!(fs::read(&path).unwrap(), bytes, "{}", path.display());
    }
}

#[test]
fn legacy_workspaces_keep_launch_disabled_without_a_rewrite() {
    let (_scratch, manager) = workspace();
    let home = manager.home.clone();
    let file = home.join("projects.json");
    let defaults = LaunchPreferences::default();
    assert!(!defaults.start_services && !defaults.start_in_tray && !defaults.close_to_tray);
    assert_eq!(manager.launch_preferences(), defaults);
    drop(manager);

    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("launch").unwrap();
    let bytes = serde_json::to_vec(&old).unwrap();
    fs::write(&file, &bytes).unwrap();
    let mut manager = Manager::open(home.clone()).unwrap();
    assert_eq!(manager.snapshot().launch, defaults);
    manager.start_on_launch().unwrap();
    assert!(!manager.running());
    assert_eq!(fs::read(&file).unwrap(), bytes);

    let tray_only = serde_json::from_str::<LaunchPreferences>(r#"{"startInTray":true}"#).unwrap();
    assert!(tray_only.start_in_tray && !tray_only.start_services && !tray_only.close_to_tray);
    manager.save_launch(tray_only).unwrap();
    let snapshot = serde_json::to_value(manager.snapshot()).unwrap();
    assert_eq!(
        snapshot["launch"],
        serde_json::json!({"startServices":false,"startInTray":true,"closeToTray":false})
    );
    assert!(snapshot.get("launchError").unwrap().is_null());
    drop(manager);
    let mut reopened = Manager::open(home).unwrap();
    assert_eq!(reopened.launch_preferences(), tray_only);
    reopened.start_on_launch().unwrap();
    assert!(!reopened.running());
}

#[test]
fn close_to_tray_persists_independently_of_startup() {
    let (_scratch, mut manager) = workspace();
    let home = manager.home.clone();
    manager
        .save_launch(LaunchPreferences {
            close_to_tray: true,
            ..Default::default()
        })
        .unwrap();
    drop(manager);

    let mut reopened = Manager::open(home).unwrap();
    let launch = reopened.launch_preferences();
    assert!(launch.close_to_tray && !launch.start_in_tray && !launch.start_services);
    reopened.start_on_launch().unwrap();
    assert!(!reopened.running());
    assert_eq!(reopened.snapshot().launch, launch);
}

#[test]
fn launch_conflict_logs_once_without_changing_project_or_port() {
    let (_scratch, mut manager) = workspace();
    let home = manager.home.clone();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut selected = manager.cfg.current().clone();
    selected.port = listener.local_addr().unwrap().port();
    manager.save_project(selected.clone()).unwrap();
    manager
        .save_launch(LaunchPreferences {
            start_services: true,
            ..Default::default()
        })
        .unwrap();
    drop(manager);
    let mut manager = Manager::open(home.clone()).unwrap();
    let before = fs::read(home.join("projects.json")).unwrap();
    let count = manager.snapshot().logs.len();
    assert!(!manager.running());
    let error = manager.start_on_launch().unwrap_err();
    assert!(error.contains(&selected.name) && error.contains(&selected.port.to_string()));
    manager.start_on_launch().unwrap();
    let snapshot = manager.snapshot();
    assert_eq!(snapshot.logs.len(), count + 1);
    assert_eq!(snapshot.logs[0].text, error);
    assert_eq!(snapshot.launch_error.as_ref(), Some(&error));
    assert_eq!(
        serde_json::to_value(&snapshot).unwrap()["launchError"],
        error
    );
    assert!(snapshot.alternative.is_some());
    assert!(!manager.running());
    assert_eq!(manager.cfg.current(), &selected);
    assert_eq!(fs::read(home.join("projects.json")).unwrap(), before);
    manager.save_launch(LaunchPreferences::default()).unwrap();
    assert!(!manager.snapshot().launch.start_services);
    manager.control(Action::Stop, None, None).unwrap();
    assert!(manager.control(Action::Start, None, None).is_err());
    assert_eq!(manager.snapshot().launch_error, Some(error));
    manager.save_project(project(&manager)).unwrap();
    assert!(manager.snapshot().launch_error.is_none());
    manager.select(selected.id).unwrap();
    assert!(manager.snapshot().launch_error.is_none());
}

#[test]
fn lock_is_exclusive_per_workspace_and_released_on_drop() {
    let (scratch, manager) = workspace();
    let path = manager.home.clone();
    assert!(Manager::open(path.clone()).is_err());
    let _other = Manager::open(scratch.path().join("other")).unwrap();
    drop(manager);
    assert!(Manager::open(path).is_ok());
}

#[test]
fn removed_project_keeps_files_and_recovers_identity_after_reopening() {
    let (_scratch, mut manager) = workspace();
    let home = manager.home.clone();
    let welcome = manager.cfg.selected.clone();
    assert!(manager.remove(welcome.clone()).is_err());
    let site = project(&manager);
    let index = Path::new(&site.root).join("index.php");
    fs::write(&index, "user code").unwrap();
    manager.save_project(site.clone()).unwrap();
    let saved = manager.cfg.current().clone();
    assert_eq!(saved.name, "Test site");
    assert_ne!(saved.id, welcome);
    let private = home.join("projects").join(&saved.id);
    fs::create_dir_all(&private).unwrap();
    fs::write(private.join("sentinel"), "private data").unwrap();
    drop(manager);

    let mut manager = Manager::open(home.clone()).unwrap();
    assert_eq!(manager.cfg.current(), &saved);
    assert!(manager.save_project(site.clone()).is_err());
    manager.remove(saved.id.clone()).unwrap();
    assert_eq!(manager.cfg.selected, welcome);
    assert!(manager.select(saved.id.clone()).is_err());
    drop(manager);

    let mut manager = Manager::open(home).unwrap();
    assert_eq!(manager.cfg.archived, std::slice::from_ref(&saved));
    manager.save_project(site).unwrap();
    assert_eq!(manager.cfg.current(), &saved);
    assert!(manager.cfg.archived.is_empty());
    assert_eq!(fs::read_to_string(index).unwrap(), "user code");
    assert_eq!(
        fs::read_to_string(private.join("sentinel")).unwrap(),
        "private data"
    );
}

#[test]
fn rejected_changes_leave_disk_and_selection_unchanged() {
    let (_scratch, mut manager) = workspace();
    let file = manager.home.join("projects.json");
    let bytes = fs::read(&file).unwrap();
    let params = manager.cfg.settings.clone();
    let welcome = manager.cfg.current().clone();
    let mut site = project(&manager);
    for port in [0, 81, 443, params.mysql_port, params.postgres_port] {
        site.port = port;
        assert!(manager.save_project(site.clone()).is_err());
    }
    site.port = manager.cfg.alternative(&mut Default::default()).unwrap();
    for name in ["", "  ", "WELCOME", "bad\nname"] {
        site.name = name.into();
        assert!(manager.save_project(site.clone()).is_err());
    }
    for port in [params.postgres_port, welcome.port] {
        let mut invalid = params.clone();
        invalid.mysql_port = port;
        assert!(manager.save_settings(invalid).is_err());
    }
    assert_eq!(manager.cfg.current(), &welcome);
    assert_eq!(manager.cfg.settings, params);
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn service_logs_follow_current_project_and_never_create_missing_files() {
    let (_scratch, mut manager) = workspace();
    let work = manager.home.join("projects").join(&manager.cfg.selected);
    for (id, path) in [
        (ServiceId::Apache, "web/error.log"),
        (ServiceId::Mysql, "mysql/data/slow.log"),
        (ServiceId::Postgresql, "postgresql/data/slow.log"),
    ] {
        assert!(manager.service_log(id).is_err());
        let expected = work.join(path);
        assert!(!expected.exists());
        fs::create_dir_all(expected.parent().unwrap()).unwrap();
        fs::write(&expected, "").unwrap();
        assert_eq!(manager.service_log(id).unwrap(), expected);
    }
    assert_eq!(
        manager.service_log(ServiceId::Php).unwrap(),
        work.join("web/error.log")
    );
    manager.save_project(project(&manager)).unwrap();
    for id in ServiceId::ALL {
        assert!(manager.service_log(id).is_err());
    }
}

#[test]
fn old_workspaces_gain_defaults_and_all_services_keep_saved_options() {
    let (_scratch, manager) = workspace();
    let home = manager.home.clone();
    let file = home.join("projects.json");
    let project = manager.cfg.current().clone();
    let before = manager.cfg.settings.clone();
    drop(manager);

    let mut old = serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap();
    for k in [
        "apacheOptions",
        "phpOptions",
        "mysqlOptions",
        "postgresOptions",
    ] {
        old["settings"].as_object_mut().unwrap().remove(k).unwrap();
    }
    let bytes = serde_json::to_vec(&old).unwrap();
    fs::write(&file, &bytes).unwrap();
    let mut manager = Manager::open(home.clone()).unwrap();
    assert_eq!(manager.snapshot().settings, before);
    assert_eq!(fs::read(&file).unwrap(), bytes);

    let mut next = before;
    next.apache_options.keep_alive_timeout_sec = 25;
    next.php_options.debug = true;
    next.php_options.upload_mb = 96;
    next.php_options.post_mb = 128;
    next.mysql_options.slow_query_log = true;
    next.postgres_options.work_mem_mb = 24;
    manager.save_settings(next.clone()).unwrap();
    drop(manager);
    let mut reopened = Manager::open(home).unwrap();
    assert_eq!(reopened.snapshot().settings, next);
    assert_eq!(reopened.cfg.current(), &project);
    let saved = fs::read(&file).unwrap();
    for index in 0..4 {
        let mut bad = next.clone();
        match index {
            0 => bad.php_options.post_mb = 8,
            1 => bad.apache_options.timeout_sec = 0,
            2 => bad.mysql_options.max_connections = 0,
            _ => bad.postgres_options.slow_query_ms = -5,
        }
        assert!(reopened.save_settings(bad).is_err());
        assert_eq!(reopened.snapshot().settings, next);
        assert_eq!(fs::read(&file).unwrap(), saved);
    }
}

#[test]
fn invalid_saved_id_does_not_overwrite_existing_workspace() {
    let (_scratch, manager) = workspace();
    let home = manager.home.clone();
    drop(manager);
    let file = home.join("projects.json");
    let mut config: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    config["selected"] = "../other".into();
    config["projects"][0]["id"] = "../other".into();
    let malformed = serde_json::to_vec(&config).unwrap();
    fs::write(&file, &malformed).unwrap();
    assert!(Manager::open(home).is_err());
    assert_eq!(fs::read(file).unwrap(), malformed);
}

#[test]
fn rejects_private_document_roots_and_ancestors() {
    let (scratch, mut manager) = workspace();
    let mut site = project(&manager);
    for path in [
        scratch.path().to_owned(),
        manager.home.clone(),
        manager.home.join("sample"),
        manager.home.join("sample/public/.."),
    ] {
        site.root = path.to_str().unwrap().to_owned();
        assert!(manager.save_project(site.clone()).is_err());
    }
    assert_eq!(manager.cfg.projects.len(), 1);
}

#[test]
fn database_port_overrides_can_be_cleared_and_follow_later_settings_changes() {
    let (_tmp, mut w) = workspace();
    w.save_project(project(&w)).unwrap();
    let original = w.cfg.current().clone();
    let mut edit = original.clone();
    edit.mysql_port = Some(13308);
    edit.postgres_port = Some(15435);
    edit.name = "stale form data".into();
    w.save_project_ports(edit).unwrap();
    assert_eq!(w.cfg.current().name, original.name);
    let mut defaults = w.cfg.settings.clone();
    defaults.mysql_port = 13309;
    defaults.postgres_port = 15436;
    w.save_settings(defaults.clone()).unwrap();
    assert_eq!(w.snapshot().services[2].port, Some(13308));
    assert_eq!(w.snapshot().services[3].port, Some(15435));
    w.save_project_ports(original.clone()).unwrap();
    assert_eq!(w.cfg.current(), &original);
    defaults.mysql_port = 13306;
    w.save_settings(defaults).unwrap();
    let home = w.home.clone();
    drop(w);
    let mut reopened = Manager::open(home).unwrap();
    assert_eq!(reopened.snapshot().services[2].port, Some(13306));
    assert_eq!(reopened.snapshot().services[3].port, Some(15436));
}

#[test]
fn port_changes_reject_invalid_settings_and_never_rewrite_imported_configs() {
    let (_tmp, mut w) = workspace();
    w.save_project(project(&w)).unwrap();
    let mut p = w.cfg.current().clone();
    let file = Path::new(&p.root).join("configuration.php");
    fs::write(&file, "custom database configuration").unwrap();
    p.mysql_port = Some(p.port);
    assert!(w.save_project_ports(p.clone()).is_err());
    assert!(w.cfg.current().mysql_port.is_none());
    p.mysql_port = Some(13308);
    w.save_project_ports(p.clone()).unwrap();
    assert!(w.sync_cms_port(&p.id).is_err());
    assert!(w.sync_cms_port("stale").is_err());
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        "custom database configuration"
    );
}

#[test]
fn port_checks_cover_all_stopped_services_and_refresh_after_release() {
    let (_scratch, mut manager) = workspace();
    let listeners: Vec<_> = (0..5)
        .map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap())
        .collect();
    let ports: Vec<_> = listeners
        .iter()
        .map(|s| s.local_addr().unwrap().port())
        .collect();
    let placeholder = manager
        .home
        .join("projects.json")
        .to_str()
        .unwrap()
        .to_owned();
    let settings = &mut manager.cfg.settings;
    settings.httpd = placeholder.clone();
    settings.mysqld = placeholder.clone();
    settings.postgres = placeholder;
    settings.mysql_port = ports[3];
    settings.postgres_port = ports[4];
    let site = &mut manager.cfg.projects[0];
    site.port = ports[0];
    site.https = true;
    site.https_port = ports[1];
    site.mail = true;
    site.mail_port = ports[2];
    let busy = manager.snapshot();
    assert!(!ports.contains(&busy.alternative.unwrap()));
    assert!(busy.https_issue.unwrap().contains(&ports[1].to_string()));
    for (id, port) in [
        (ServiceId::Apache, ports[2]),
        (ServiceId::Mysql, ports[3]),
        (ServiceId::Postgresql, ports[4]),
    ] {
        let service = busy.services.iter().find(|s| s.id == id).unwrap();
        assert!(service.issue.as_ref().unwrap().contains(&port.to_string()));
    }
    drop(listeners);
    let free = manager.snapshot();
    assert!(free.alternative.is_none() && free.https_issue.is_none());
    assert!(free
        .services
        .iter()
        .filter(|s| s.id != ServiceId::Php)
        .all(|s| s.issue.is_none()));
}

#[test]
fn occupied_web_port_offers_an_unassigned_alternative() {
    let (_scratch, mut manager) = workspace();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let busy = listener.local_addr().unwrap().port();
    let mut settings = manager.cfg.settings.clone();
    // Snapshot only checks file existence. No executable will be launched.
    settings.httpd = manager.home.join("projects.json").to_str().unwrap().into();
    let next = if busy < 65534 { busy + 1 } else { 1024 };
    settings.mysql_port = next;
    settings.postgres_port = next + 1;
    manager.save_settings(settings).unwrap();
    let mut welcome = manager.cfg.current().clone();
    welcome.port = busy;
    manager.save_project(welcome).unwrap();
    let state = manager.snapshot();
    let apache = state
        .services
        .iter()
        .find(|s| s.id == ServiceId::Apache)
        .unwrap();
    assert!(apache.issue.as_ref().unwrap().contains(&busy.to_string()));
    let offered = state.alternative.unwrap();
    assert!(![busy, next, next + 1].contains(&offered));
    assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, offered)).is_ok());
    drop(listener);
    assert!(manager.snapshot().alternative.is_none());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn archived_data_blocks_incompatible_database_updates() {
    use crate::Catalog;
    let (_scratch, mut manager) = workspace();
    manager.save_project(project(&manager)).unwrap();
    let archived = manager.cfg.current().clone();
    manager.remove(archived.id.clone()).unwrap();
    let catalog = Catalog::default();
    let package = |m: &Manager, id| {
        m.runtime_packages(&catalog)
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
    };
    for (id, incompatible) in [
        (ServiceId::Mysql, "mysql-8.0.1"),
        (ServiceId::Postgresql, "postgres-14"),
    ] {
        let data = manager
            .home
            .join("projects")
            .join(&archived.id)
            .join(id.folder())
            .join("data");
        let marker = data.join(".liteamp-runtime");
        let release = package(&manager, id);
        assert_ne!(release.status, "migration");
        fs::create_dir_all(&data).unwrap();
        assert_eq!(package(&manager, id).status, "migration");
        fs::write(&marker, incompatible).unwrap();
        let blocked = package(&manager, id);
        assert_eq!(blocked.status, "migration");
        assert!(blocked.note.contains(&archived.name));
        assert_eq!(
            manager
                .install_pinned_archive(id, &data.join("absent.zip"))
                .unwrap_err(),
            blocked.note
        );
        assert_eq!(fs::read_to_string(&marker).unwrap(), incompatible);
        let mut series = release.version.split('.');
        let compatible = if id == ServiceId::Mysql {
            format!("mysql-{}", series.take(3).collect::<Vec<_>>().join("."))
        } else {
            format!("postgres-{}", series.next().unwrap())
        };
        fs::write(marker, compatible).unwrap();
        assert_eq!(package(&manager, id).status, release.status);
    }
}

#[test]
fn old_projects_load_without_changing_urls_or_enabling_services() {
    let (_scratch, manager) = workspace();
    let home = manager.home.clone();
    let file = home.join("projects.json");
    let id = manager.cfg.selected.clone();
    let port = manager.cfg.current().port;
    let mut saved = serde_json::to_value(&manager.cfg).unwrap();
    drop(manager);
    for key in [
        "host",
        "https",
        "httpsPort",
        "mail",
        "mailPort",
        "aliases",
        "wildcard",
        "rewrite",
    ] {
        saved["projects"][0].as_object_mut().unwrap().remove(key);
    }
    fs::write(file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let mut manager = Manager::open(home).unwrap();
    let p = manager.cfg.current();
    assert_eq!(p.id, id);
    assert_eq!(p.address(), format!("http://127.0.0.1:{port}/"));
    assert!(!p.https && !p.mail);
    assert!(p.aliases.is_empty() && !p.wildcard);
    assert_eq!(p.rewrite, crate::RewriteMode::Inherit);
    assert_eq!((p.https_port, p.mail_port), (8443, 1025));
    assert!(!manager.snapshot().mail_running);
    assert!(!manager.home.join("certs").exists());
}
#[test]
fn wildcard_index_only_matches_one_label_under_the_primary_host() {
    let (_scratch, manager) = workspace();
    let mut cfg = manager.cfg.clone();
    let mut primary = cfg.current().clone();
    primary.wildcard = true;
    primary.aliases = vec!["alias.localhost".into()];
    let mut second = primary.clone();
    second.id = uuid::Uuid::new_v4().simple().to_string();
    second.name = "Other".into();
    second.wildcard = false;
    for (name, valid) in [
        ("alias.localhost", false),
        ("welcome.localhost", false),
        ("blog.welcome.localhost", false),
        ("nested.blog.welcome.localhost", true),
        ("blog.alias.localhost", true),
        ("welcome.test", true),
    ] {
        for as_alias in [false, true] {
            if as_alias && name.ends_with(".test") {
                continue;
            }
            second.host = if as_alias { "other.localhost" } else { name }.into();
            second.aliases = if as_alias { vec![name.into()] } else { vec![] };
            cfg.projects = vec![primary.clone(), second.clone()];
            for _ in 0..2 {
                assert_eq!(cfg.validate().is_ok(), valid, "{name} as alias={as_alias}");
                cfg.projects.reverse();
            }
        }
    }
}

#[test]
fn virtual_hosts_round_trip_and_reject_ambiguous_routes_in_either_order() {
    let (_tmp, mut manager) = workspace();
    let mut main = manager.cfg.current().clone();
    main.aliases = vec![" PREVIEW.Localhost ".into()];
    main.wildcard = true;
    main.rewrite = crate::RewriteMode::Htaccess;
    manager.save_project(main.clone()).unwrap();
    let mut other = project(&manager);
    other.host = "shop.localhost".into();
    other.aliases = vec!["preview.localhost".into()];
    assert!(manager.save_project(other.clone()).is_err());
    other.aliases = vec!["demo.welcome.localhost".into()];
    assert!(manager.save_project(other.clone()).is_err());
    other.aliases = vec!["store.example.localhost".into()];
    manager.save_project(other).unwrap();
    main.host = "example.localhost".into();
    assert!(manager.save_project(main).is_err());
    let home = manager.home.clone();
    drop(manager);
    let manager = Manager::open(home).unwrap();
    let main = &manager.cfg.projects[0];
    assert_eq!(main.host, "welcome.localhost");
    assert_eq!(main.aliases, ["preview.localhost"]);
    assert!(main.wildcard);
    assert_eq!(main.rewrite, crate::RewriteMode::Htaccess);
    assert!(main.accepts_alternate("demo.welcome.localhost"));
    assert!(!main.accepts_alternate("demo.sub.welcome.localhost"));
    assert!(!main.accepts_alternate("user@demo.welcome.localhost"));
}
#[test]
fn standard_web_ports_are_shared_across_projects_and_omitted_from_urls() {
    let (_tmp, mut manager) = workspace();
    let mut welcome = manager.cfg.current().clone();
    welcome.port = 80;
    welcome.https = true;
    welcome.https_port = 443;
    manager.save_project(welcome.clone()).unwrap();
    assert_eq!(
        manager.cfg.current().address(),
        "https://welcome.localhost/"
    );
    let mut shop = project(&manager);
    shop.host = " Shop.Localhost ".into();
    shop.port = 80;
    shop.https = true;
    shop.https_port = 443;
    manager.save_project(shop).unwrap();
    let mut shop = manager.cfg.current().clone();
    assert_eq!(shop.address(), "https://shop.localhost/");
    shop.https = false;
    assert_eq!(shop.address(), "http://shop.localhost/");
    shop.https = true;
    shop.https_port = 8443;
    assert_eq!(shop.address(), "https://shop.localhost:8443/");
    assert!(!manager.home.join("certs").exists());
}
#[test]
fn reject_duplicate_domains_port_conflicts_and_cross_project_actions() {
    let (_scratch, mut manager) = workspace();
    let mut p = project(&manager);
    for host in [
        "welcome.localhost",
        "store.com",
        "site.test:8000",
        "https://site.test",
        "abc..localhost",
        "*.test",
        "abc/../bad.test",
    ] {
        p.host = host.into();
        assert!(manager.save_project(p.clone()).is_err(), "{host}");
    }
    p.host = "store.localhost".into();
    p.https = true;
    for https in [80, 0, p.port, manager.cfg.settings.mysql_port] {
        p.https_port = https;
        assert!(manager.save_project(p.clone()).is_err());
    }
    p.https_port = 8443;
    p.mail = true;
    for smtp in [443, 80, p.port, 8443, manager.cfg.settings.postgres_port] {
        p.mail_port = smtp;
        assert!(manager.save_project(p.clone()).is_err());
    }
    assert!(manager.mail_delete("stale", None).is_err());
    assert!(manager.map_domain(true, "stale").is_err());
    assert_eq!(manager.cfg.projects.len(), 1);
}
