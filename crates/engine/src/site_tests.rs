//! Opt-in Windows test using the real workspace, PHP, mod_ssl and SMTP.
//! Only the temporary curl process sees the generated public root.
#![cfg(windows)]

use crate::{config::free, tls, web::https_request, Action, Manager, ServiceId};
use std::{
    fs,
    net::{Ipv4Addr, TcpListener},
    path::Path,
};

struct TestCa(keyring::Entry);
impl Drop for TestCa {
    fn drop(&mut self) {
        let _ = self.0.delete_credential();
    }
}

fn listener(preferred: u16) -> TcpListener {
    let port = if free(preferred) { preferred } else { 0 };
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap()
}

#[test]
#[ignore = "requires Windows Apache, two PHP builds, MySQL, free 80/443, and credential store"]
fn two_sites_share_standard_ports_with_independent_php_and_databases() {
    use crate::{db::Engine, vault, PhpRuntime};
    use std::io::{Read, Write};
    fn http(host: &str) -> String {
        let mut socket = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, 80)).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        write!(
            socket,
            "GET / HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        response
    }
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().join("workspace");
    let _ca = TestCa(tls::entry(&home).unwrap());
    let mut w = Manager::open(home.clone()).unwrap();
    let primary = w.cfg.settings.php.clone();
    let alternate = std::env::var("LITEAMP_PHP_ALT").unwrap();
    let mut cleanup = Vec::new();
    let mut sites = Vec::new();
    let mut versions = Vec::new();
    let reserved = [(); 4].map(|_| listener(0));
    let [mail1, mail2, db1, db2] = reserved.each_ref().map(|s| s.local_addr().unwrap().port());
    drop(reserved);
    let ca = w.security_info().unwrap().certificate;
    for (i, binary) in [primary.clone(), alternate].into_iter().enumerate() {
        let mut p = w.cfg.current().clone();
        if i == 1 {
            let other = scratch.path().join("second");
            fs::create_dir(&other).unwrap();
            p.id.clear();
            p.root = other.to_str().unwrap().to_owned();
            p.php_runtime = Some(PhpRuntime {
                php: binary.clone(),
                fpm: String::new(),
            });
        }
        p.name = format!("Site {i}");
        p.host = format!("site{i}.localhost");
        p.aliases = vec![format!("preview{i}.localhost")];
        p.wildcard = true;
        p.https = true;
        p.port = 80;
        p.https_port = 443;
        p.mail = true;
        p.mail_port = [mail1, mail2][i];
        p.mysql = true;
        p.mysql_port = Some([db1, db2][i]);
        fs::write(Path::new(&p.root).join("index.php"),
            format!("<?php echo '{i}/', PHP_VERSION, '/', $_SERVER['SERVER_PORT'], '/', ini_get('smtp_port');")).unwrap();
        w.save_project(p).unwrap();
        let p = w.cfg.current().clone();
        let credentials = vault::entry(&p.id, Engine::MySql).unwrap();
        assert!(matches!(
            credentials.get_password(),
            Err(keyring::Error::NoEntry)
        ));
        cleanup.push(TestCa(credentials));
        let version = std::process::Command::new(binary)
            .args(["-n", "-r", "echo PHP_VERSION;"])
            .output()
            .unwrap();
        versions.push(String::from_utf8(version.stdout).unwrap());
        assert!(w.snapshot().alternative.is_none());
        w.control(Action::Start, None, None).unwrap();
        assert_eq!(
            w.credentials(ServiceId::Mysql).unwrap().port,
            p.mysql_port.unwrap()
        );
        sites.push(p);
    }
    assert_ne!(versions[0], versions[1]);
    assert_eq!(w.snapshot().running_projects.len(), 2);
    assert_eq!(w.snapshot().settings.php, primary);
    assert!(w.remove(sites[0].id.clone()).is_err());
    assert!(w.save_settings(w.cfg.settings.clone()).is_err());
    for (i, p) in sites.iter().enumerate() {
        for host in [&p.host, &p.aliases[0], &format!("store.{}", p.host)] {
            let response = https_request(host, 443, Path::new(&ca));
            assert!(
                response.status.success(),
                "{host} {}",
                String::from_utf8_lossy(&response.stderr)
            );
            assert_eq!(
                String::from_utf8(response.stdout).unwrap(),
                format!("{i}/{}/443/{}", versions[i], p.mail_port)
            );
            assert!(http(host).ends_with(&format!("{i}/{}/80/{}", versions[i], p.mail_port)));
        }
    }
    w.select(sites[0].id.clone()).unwrap();
    // Switching PHP on a background site should keep both DBs and the
    // selected site's web listener. A broken replacement must roll back.
    let mut other = sites[1].clone();
    other.php_runtime = None;
    w.save_project(other.clone()).unwrap();
    assert!(http(&sites[1].host).contains(&versions[0]));
    assert!(w.snapshot().running_projects.iter().all(|p| p.mysql));
    let invalid = scratch.path().join("broken-php.exe");
    fs::write(&invalid, b"not a PHP distribution").unwrap();
    other.php_runtime = Some(PhpRuntime {
        php: invalid.to_string_lossy().into_owned(),
        fpm: String::new(),
    });
    assert!(w
        .save_project(other)
        .unwrap_err()
        .contains("previous PHP build"));
    assert!(w.cfg.projects[1].php_runtime.is_none());
    assert!(http(&sites[1].host).contains(&versions[0]));
    assert!(http(&sites[0].host).contains(&versions[0]));
    w.save_project(sites[1].clone()).unwrap();
    assert!(http(&sites[1].host).contains(&versions[1]));
    assert!(w.snapshot().running_projects.iter().all(|p| p.mysql));
    w.control_project(&sites[1].id, Action::Stop, None, None)
        .unwrap();
    assert_eq!(w.snapshot().selected, sites[0].id);
    assert_eq!(w.snapshot().running_projects.len(), 1);
    assert!(http(&sites[1].host).starts_with("HTTP/1.1 404"));
    assert!(http("preview1.localhost").starts_with("HTTP/1.1 404"));
    assert!(http("store.site1.localhost").starts_with("HTTP/1.1 404"));
    assert!(http("store.site0.localhost").contains(&versions[0]));
    assert!(http(&sites[0].host).contains(&versions[0]));
    assert_eq!(w.credentials(ServiceId::Mysql).unwrap().port, db1);
    w.control_project(&sites[1].id, Action::Start, Some(ServiceId::Php), None)
        .unwrap();
    assert!(http(&sites[1].host).contains(&versions[1]));
    w.stop_all().unwrap();
    assert!(!w.running());
    for port in [80, 443, mail1, mail2, db1, db2] {
        assert!(free(port), "port {port} still busy");
    }
    drop(w);
    let reopened = Manager::open(home).unwrap();
    assert_eq!(reopened.cfg.projects, sites);
    assert!(!reopened.running());
}

#[test]
#[ignore = "requires Windows Apache with mod_ssl, PHP and an unlocked credential store"]
fn custom_https_site_delivers_php_mail_locally() {
    for key in ["LITEAMP_HTTPD", "LITEAMP_PHP"] {
        let path = std::env::var_os(key).unwrap_or_else(|| panic!("Set {key}"));
        assert!(Path::new(&path).is_file());
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let key = tls::entry(home).unwrap();
    assert!(matches!(key.get_password(), Err(keyring::Error::NoEntry)));
    let cleanup = TestCa(key);
    let mut manager = Manager::open(home.to_owned()).unwrap();
    let mut p = manager.cfg.current().clone();
    let [http, https, mail] = [80, 443, 1025]
        .map(listener)
        .map(|s| s.local_addr().unwrap().port());
    eprintln!("Site test using HTTP {http}, HTTPS {https}, SMTP {mail}");
    p.host = "site.localhost".into();
    p.https = true;
    p.port = http;
    p.https_port = https;
    p.mail = true;
    p.mail_port = mail;
    let index = Path::new(&p.root).join("index.php");
    manager.save_project(p).unwrap();
    let info = manager.security_info().unwrap();
    assert!(!info.trusted);
    assert!(info.domain_ready);
    let ca = Path::new(&info.certificate);
    assert!(ca.is_file() && ca.starts_with(home));
    // Refuse the send if this PHP runtime has not loaded the expected
    // private configuration or the request isn't for our HTTPS endpoint.
    let page = r#"<?php
if (($_SERVER['HTTPS'] ?? '') !== 'on' || $_SERVER['SERVER_NAME'] !== 'site.localhost'
    || (int)$_SERVER['SERVER_PORT'] !== @https@ || ini_get('SMTP') !== '127.0.0.1'
    || (int)ini_get('smtp_port') !== @smtp@ || ini_get('sendmail_path')) {
    exit('unexpected web or SMTP settings');
}
echo mail('recipient@example.invalid', 'Test receipt', 'Captured by LiteAMP') ? 'sent' : 'failed';
"#;
    fs::write(
        index,
        page.replace("@https@", &https.to_string())
            .replace("@smtp@", &mail.to_string()),
    )
    .unwrap();
    manager
        .control(Action::Start, Some(ServiceId::Apache), None)
        .unwrap();
    assert!(manager.snapshot().mail_running);
    assert!(
        manager.url().is_err(),
        "Browser launch must wait for explicit trust"
    );
    // On the shared listener an unregistered SNI is rejected before
    // handshake (35). Direct HTTPS rejects the certificate name (60).
    let rejected = https_request("wrong.localhost", https, ca).status.code();
    assert!(rejected == Some(60) || (https == 443 && rejected == Some(35)));
    assert!(manager.mail_list().is_empty());
    let response = https_request("site.localhost", https, ca);
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stderr)
    );
    assert_eq!(String::from_utf8(response.stdout).unwrap(), "sent");
    let inbox = manager.mail_list();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].subject, "Test receipt");
    assert!(inbox[0].to.contains("recipient@example.invalid"));
    let message = manager.mail_read(&inbox[0].id).unwrap();
    assert_eq!(message.text.trim(), "Captured by LiteAMP");
    manager.control(Action::Stop, None, None).unwrap();
    assert!(!manager.snapshot().mail_running);
    for port in [http, https, mail] {
        assert!(free(port), "port {port} is still in use");
    }
    drop(manager);
    drop(cleanup);
    assert!(matches!(
        tls::entry(home).unwrap().get_password(),
        Err(keyring::Error::NoEntry)
    ));
}
