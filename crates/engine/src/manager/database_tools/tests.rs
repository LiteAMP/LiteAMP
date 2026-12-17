use super::*;
use crate::{db::Engine, manager::Action, vault};
use std::{fs, net::TcpListener, sync::Mutex};

#[test]
fn stream_reports_partial_source_bytes_and_preserves_sql() {
    // Simulate a client that pauses while it applies the first statement.
    #[derive(Default)]
    struct SlowClient(Vec<u8>);
    impl io::Write for SlowClient {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let input = b"\xef\xbb\xbf\\restrict old\nSELECT 1;\nSELECT 2;\n\\unrestrict old\n";
    let expected = b"SELECT 1;\nSELECT 2;\n";
    let size = input.len() as u64;
    let recorded = Mutex::new(Vec::new());
    let mut output = SlowClient::default();
    let consumed = native::stream_sql(
        input.as_slice(),
        &mut output,
        true,
        Some(&|n, total| recorded.lock().unwrap().push((n, total))),
        size,
    )
    .unwrap();
    assert_eq!(consumed, size);
    assert_eq!(output.0, expected);
    let reports = recorded.into_inner().unwrap();
    assert!(reports
        .iter()
        .any(|(n, total)| *n > 0 && *n < size && *total == size));
    assert!(reports.iter().all(|(n, total)| n < total));
}

#[test]
fn csv_and_xml_distinguish_null_from_empty_and_preserve_delimiters() {
    let csv = b"a,b,c,d\r\nNULLTOKEN,\"\",\"a\r\nb\",\"\"\"&,\"\r\n1,2,3,4\r\n";
    let xml = br#"<resultset><row><field name="a" xsi:nil="true" /><field name="b"></field><field name="c">a
b</field><field name="d">&quot;&amp;,</field></row><row><field name="a">1</field></row></resultset>"#;
    for (bytes, pg) in [(csv.as_slice(), true), (xml.as_slice(), false)] {
        let data = results::parse(bytes, pg, 1, "NULLTOKEN").unwrap();
        assert_eq!(data.columns, ["a", "b", "c", "d"]);
        assert!(data.truncated);
        let newline = if pg { "\r\n" } else { "\n" };
        assert_eq!(
            data.rows,
            vec![vec![
                None,
                Some(String::new()),
                Some(format!("a{newline}b")),
                Some("\"&,".into())
            ]]
        );
    }
}

#[test]
fn reject_invalid_inputs_and_never_follow_a_snapshot_path() {
    let temp = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(temp.path().join("workspace")).unwrap();
    let id = ServiceId::Mysql;
    let outside = temp.path().join("outside.sql");
    fs::write(&outside, b"PGDMP\0").unwrap();
    assert!(open_sql(&outside).is_err());
    fs::write(&outside, b" ").unwrap();
    assert!(open_sql(&outside).is_err());
    assert!(manager.db_snapshot(id, "x\ny").is_err());
    assert!(manager.db_query(id, &"x".repeat(65537)).is_err());
    assert!(manager.db_tables(id).is_err());
    assert!(manager.db_snapshots(ServiceId::Php).is_err());
    assert!(manager.db_snapshots(id).unwrap().is_empty());
    for key in ["../outside", "", "................................"] {
        assert!(manager.db_restore(id, key).is_err());
        assert!(manager.db_delete_snapshot(id, key).is_err());
    }
    assert!(outside.is_file());
}

struct TestCredential(keyring::Entry);

impl Drop for TestCredential {
    fn drop(&mut self) {
        let _ = self.0.delete_credential();
    }
}

fn workspace(path: PathBuf, id: ServiceId, maria: bool) -> (Manager, TestCredential) {
    let mut m = Manager::open(path).unwrap();
    let engine = if id == ServiceId::Mysql {
        Engine::MySql
    } else {
        Engine::Postgres
    };
    let entry = vault::entry(&m.cfg.selected, engine).unwrap();
    assert!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)));
    let guard = TestCredential(entry);
    let port = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let settings = &mut m.cfg.settings;
    match engine {
        Engine::MySql => {
            settings.mysql_port = port;
            if maria {
                settings.mariadbd = std::env::var("LITEAMP_MARIADBD").unwrap();
                m.cfg.projects[0].mariadb = true;
            } else {
                settings.mysqld = std::env::var("LITEAMP_MYSQLD").unwrap();
            }
        }
        Engine::Postgres => {
            settings.postgres_port = port;
            settings.postgres = std::env::var("LITEAMP_POSTGRES").unwrap();
        }
    }
    m.control(Action::Start, Some(id), None).unwrap();
    (m, guard)
}

fn roundtrip(id: ServiceId, maria: bool) {
    let temp = tempfile::tempdir().unwrap();
    let (mut m, _credential) = workspace(temp.path().join("source site"), id, maria);
    assert!(m.db_tables(id).unwrap().is_empty());
    let version = m.db_query(id, "SELECT version();").unwrap();
    let version = version.rows[0][0].as_deref().unwrap();
    assert_eq!(version.contains("MariaDB"), maria);
    assert_eq!(version.contains("PostgreSQL"), id == ServiceId::Postgresql);
    let sample = m
        .db_query(
            id,
            "SELECT NULL AS a, '' AS b, 'NULL' AS c, 'A & B < C' AS d;",
        )
        .unwrap();
    assert_eq!(sample.columns, ["a", "b", "c", "d"]);
    assert_eq!(
        sample.rows[0],
        [
            None,
            Some(String::new()),
            Some("NULL".into()),
            Some("A & B < C".into())
        ]
    );
    assert!(m.db_query(id, "\\q\nSELECT 1;").is_err());

    m.db_query(id, "CREATE TABLE items(id int PRIMARY KEY, title text);")
        .unwrap();
    assert_eq!(
        m.db_preview(id, "items", 0).unwrap().columns,
        ["id", "title"]
    );
    let rows: Vec<String> = (1..=101).map(|n| format!("({n},'Item {n}')")).collect();
    m.db_query(id, &format!("INSERT INTO items VALUES {};", rows.join(",")))
        .unwrap();
    m.db_query(
        id,
        "CREATE VIEW totals AS SELECT count(*) AS amount FROM items;",
    )
    .unwrap();
    assert_eq!(m.db_tables(id).unwrap(), ["items", "totals"]);
    assert!(m.db_preview(id, "items; DROP TABLE items", 0).is_err());
    let page = m.db_preview(id, "items", 0).unwrap();
    assert_eq!(page.rows.len(), 100);
    assert!(page.truncated);
    let page = m.db_preview(id, "items", 100).unwrap();
    assert_eq!(page.rows.len(), 1);
    assert!(!page.truncated);

    let sql = temp.path().join("full export.sql");
    m.db_export(id, &sql).unwrap();
    assert!(m.db_export(id, &sql).is_err());
    m.db_snapshot(id, "Milestone").unwrap();
    let snapshot = m.db_snapshots(id).unwrap().pop().unwrap();
    assert_eq!(snapshot.name, "Milestone");
    m.db_query(id, "CREATE TABLE garbage(id int); DELETE FROM items;")
        .unwrap();
    m.db_restore(id, &snapshot.id).unwrap();
    assert_eq!(m.db_tables(id).unwrap(), ["items", "totals"]);
    assert_eq!(
        m.db_preview(id, "totals", 0).unwrap().rows[0][0].as_deref(),
        Some("101")
    );
    assert_eq!(m.db_snapshots(id).unwrap().len(), 2);

    let bad = temp.path().join("invalid.sql");
    fs::write(&bad, "CREATE TABLE partial(id int);\nINVALID SQL;\n").unwrap();
    let reason = m.db_import(id, &bad).unwrap_err();
    assert!(reason.contains("Recovered"), "{reason}");
    assert_eq!(m.db_tables(id).unwrap(), ["items", "totals"]);
    if id == ServiceId::Postgresql {
        m.db_query(
            id,
            "CREATE SCHEMA archive; CREATE TABLE archive.\"x\"\"y\" (n int);",
        )
        .unwrap();
        assert_eq!(m.db_preview(id, "archive.x\"y", 0).unwrap().columns, ["n"]);
        m.db_query(id, "DROP SCHEMA public CASCADE;").unwrap();
    } else {
        m.db_query(id, "DELETE FROM items;").unwrap();
    }
    m.db_import(id, &sql).unwrap();
    assert_eq!(m.db_tables(id).unwrap(), ["items", "totals"]);
    assert_eq!(
        m.db_preview(id, "totals", 0).unwrap().rows[0][0].as_deref(),
        Some("101")
    );
    let site_sql = temp.path().join("site.sql");
    let recorded = Mutex::new(Vec::new());
    let progress = |bytes, total| recorded.lock().unwrap().push((bytes, total));
    m.dump_site_db_progress(id, &site_sql, &progress).unwrap();
    let size = site_sql.metadata().unwrap().len();
    let exported = std::mem::take(&mut *recorded.lock().unwrap());
    assert_eq!(exported.first(), Some(&(0, 0)));
    assert_eq!(exported.last(), Some(&(size, 0)));
    assert!(exported.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    let altered = m
        .work()
        .join(id.folder())
        .join("snapshots")
        .join(format!("{}.sql", snapshot.id));
    fs::write(altered, "DROP TABLE items;").unwrap();
    assert!(m
        .db_restore(id, &snapshot.id)
        .unwrap_err()
        .contains("incomplete"));
    m.control(Action::Stop, Some(id), None).unwrap();
    m.db_delete_snapshot(id, &snapshot.id).unwrap();
    assert_eq!(m.db_snapshots(id).unwrap().len(), 3);

    let (mut clone, _clone_credential) = workspace(temp.path().join("clone site"), id, maria);
    assert_ne!(clone.cfg.selected, m.cfg.selected);
    // The native client can fail after consuming the full input pipe.
    assert!(clone.load_site_db_progress(id, &bad, &progress).is_err());
    let failed = std::mem::take(&mut *recorded.lock().unwrap());
    assert!(!failed.is_empty() && failed.iter().all(|(n, total)| n < total));
    clone
        .load_site_db_progress(id, &site_sql, &progress)
        .unwrap();
    let loaded = recorded.into_inner().unwrap();
    assert_eq!(loaded.first(), Some(&(0, size)));
    assert_eq!(loaded.last(), Some(&(size, size)));
    assert!(loaded.iter().all(|(_, total)| *total == size));
    assert!(loaded.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(
        clone.db_preview(id, "totals", 0).unwrap().rows[0][0].as_deref(),
        Some("101")
    );
    clone.control(Action::Stop, Some(id), None).unwrap();
}

#[test]
#[ignore = "requires LITEAMP_MYSQLD and an unlocked credential store"]
fn mysql_tools() {
    roundtrip(ServiceId::Mysql, false);
}

#[test]
#[ignore = "requires LITEAMP_MARIADBD and an unlocked credential store"]
fn maria_tools() {
    roundtrip(ServiceId::Mysql, true);
}

#[test]
#[ignore = "requires LITEAMP_POSTGRES and an unlocked credential store"]
fn postgres_tools() {
    roundtrip(ServiceId::Postgresql, false);
}
