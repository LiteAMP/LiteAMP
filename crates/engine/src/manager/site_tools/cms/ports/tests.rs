use super::*;

const JOOMLA: &str = "<?php\r\nclass JConfig {\r\n\
    \tpublic $dbtype = 'mysqli';\r\n\
    \tpublic $dbprefix = 'jabc_';\r\n\
    \tpublic $dbencryption = 0;\r\n\
    \tpublic $host = '127.0.0.1:13306';\r\n\
    \tpublic $db = 'liteamp_example';\r\n\
    \tpublic $user = 'liteamp';\r\n\
    \tpublic $password = 'sample';\r\n\
    \tpublic $smtpport = 13306;\r\n\
    \tpublic $other = '127.0.0.1:13306';\r\n}";

const WORDPRESS: &str = "<?php\n\
    define('DB_NAME', 'liteamp_example');\n\
    define('DB_USER', 'liteamp');\n\
    define('DB_PASSWORD', 'sample');\n\
    define('DB_HOST', '127.0.0.1:13306');\n\
    define('AUTH_KEY', 'untouched');\n\
    $liteampUrl = 'http://127.0.0.1:13306';\n\
    if (PHP_SAPI !== 'cli') { define('WP_HOME', $liteampUrl); }\n";

fn target() -> Credentials {
    Credentials {
        user: "liteamp".into(),
        database: "liteamp_example".into(),
        password: "sample".into(),
        host: "127.0.0.1",
        port: 3307,
    }
}

#[test]
fn retargets_only_the_database_host_and_preserves_line_endings() {
    for (wp, text) in [
        (false, JOOMLA.to_owned()),
        (false, JOOMLA.replace('\'', "\"")),
        (true, WORDPRESS.to_owned()),
    ] {
        let expected = text.replacen("127.0.0.1:13306", "127.0.0.1:3307", 1);
        assert_eq!(retarget(&text, wp, &target()).unwrap(), expected);
    }
}

#[test]
fn customized_connections_and_wrong_owners_are_never_rewritten() {
    for text in [
        JOOMLA.replace("liteamp_example", "another_database"),
        JOOMLA.replace("mysqli", "pgsql"),
        JOOMLA.replace("'liteamp'", "'another_user'"),
        JOOMLA.replace("sample", "different"),
        JOOMLA.replace("127.0.0.1", "other.example"),
        JOOMLA.replace("13306", "65536"),
        JOOMLA.replace("'127.0.0.1:13306'", "getenv('HOST')"),
        format!("{JOOMLA}\npublic $host = '127.0.0.1:13307';"),
    ] {
        assert!(retarget(&text, false, &target()).is_none());
    }
    let duplicate = format!("{WORDPRESS}\ndefine(\"DB_HOST\", getenv('HOST'));");
    assert!(retarget(&duplicate, true, &target()).is_none());
    let commented = WORDPRESS
        .replace("define('DB_HOST'", "/*\ndefine('DB_HOST'")
        .replace("define('AUTH_KEY'", "*/\ndefine('AUTH_KEY'");
    assert!(retarget(&commented, true, &target()).is_none());
}

#[test]
fn apply_and_rollback_preserve_readonly_and_do_not_clobber_later_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("configuration.php");
    fs::write(&path, JOOMLA).unwrap();
    let original = fs::metadata(&path).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let change = PortChange::prepare(path.clone(), false, &target())
        .unwrap()
        .unwrap();
    change.apply().unwrap();
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert!(PortChange::prepare(path.clone(), false, &target())
        .unwrap()
        .is_none());
    change.rollback().unwrap();
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(fs::read_to_string(&path).unwrap(), JOOMLA);
    fs::set_permissions(&path, original).unwrap();
    fs::write(&path, "edited independently").unwrap();
    assert!(change.apply().is_err());
    assert!(change.rollback().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "edited independently");
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
#[cfg(windows)]
fn failed_replacement_preserves_the_original_and_removes_the_temporary_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("configuration.php");
    fs::write(&path, JOOMLA).unwrap();
    let original = fs::metadata(&path).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let change = PortChange::prepare(path.clone(), false, &target())
        .unwrap()
        .unwrap();
    // Another program allows reads and writes, but holds the file open
    // without FILE_SHARE_DELETE, so Windows cannot complete the rename.
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    assert!(change.apply().is_err());
    drop(lock);
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(fs::read_to_string(&path).unwrap(), JOOMLA);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    fs::set_permissions(path, original).unwrap();
}

#[test]
fn symlinked_configuration_is_not_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("wp-config.php");
    let elsewhere = tmp.path().join("custom.php");
    fs::write(&elsewhere, WORDPRESS).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
    #[cfg(windows)]
    if std::os::windows::fs::symlink_file(&elsewhere, &path).is_err() {
        return;
    }
    assert!(PortChange::prepare(path, true, &target()).is_err());
    assert_eq!(fs::read_to_string(elsewhere).unwrap(), WORDPRESS);
}
