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
    assert_eq!(
        https_request("wrong.localhost", https, ca).status.code(),
        Some(60)
    );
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
