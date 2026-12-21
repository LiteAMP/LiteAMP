use super::*;
use crate::{PhpRuntime, TemplateId};

#[test]
fn readding_a_folder_keeps_database_choices_and_honors_reviewed_edits() {
    let (_tmp, mut w, _root) = project();
    let mut site = w.cfg.current().clone();
    site.mysql = true;
    site.mariadb = true;
    site.postgresql = true;
    site.mysql_port = Some(33306);
    site.postgres_port = Some(35432);
    w.save_project(site.clone()).unwrap();
    w.remove(site.id.clone()).unwrap();
    let mut draft = site.clone();
    draft.id.clear();
    draft.mysql = false;
    draft.mariadb = false;
    draft.postgresql = false;
    draft.mysql_port = None;
    draft.postgres_port = Some(35433);
    w.save_project(draft).unwrap();
    assert_eq!(w.cfg.current(), &site);
    w.remove(site.id.clone()).unwrap();

    // Previously selected PHP may have been removed while archived.
    w.cfg.archived[0].php_runtime = Some(PhpRuntime {
        php: w.home.join("missing").display().to_string(),
        fpm: String::new(),
    });
    let (saved, initialized) = w.project_options("", &site.root).unwrap();
    assert!(!initialized);
    let mut edit = saved.unwrap();
    edit.mysql_port = None;
    edit.postgresql = false;
    edit.postgres_port = Some(35434);
    w.save_project(edit.clone()).unwrap();
    assert_eq!(w.cfg.current(), &edit);
    w.remove(edit.id.clone()).unwrap();
    edit.php_runtime = None;
    w.save_project(edit.clone()).unwrap();
    assert_eq!(w.cfg.current(), &edit);
}

#[test]
fn archived_project_cannot_be_attached_to_another_folder_or_switch_initialized_engine() {
    let (tmp, mut w, _root) = project();
    let site = w.cfg.current().clone();
    fs::create_dir_all(w.work().join("mysql/data")).unwrap();
    w.remove(site.id.clone()).unwrap();
    let other = tmp.path().join("other");
    fs::create_dir(&other).unwrap();
    let mut edit = site.clone();
    edit.root = other.display().to_string();
    assert!(w.archived_project(&edit.root).is_none());
    assert!(w
        .save_project(edit)
        .unwrap_err()
        .contains("original folder"));
    let (saved, initialized) = w.project_options("", &site.root).unwrap();
    assert!(initialized);
    let mut edit = saved.unwrap();
    edit.mariadb = !site.mariadb;
    assert!(w.save_project(edit).unwrap_err().contains("already has"));
    assert_eq!(w.archived_project(&site.root), Some(&site));
}

#[test]
fn imported_connections_are_never_rewritten() {
    let (_tmp, mut w, root) = project();
    let file = root.join("configuration.php");
    let custom = "<?php\npublic $host = '127.0.0.1:13306';";
    fs::write(&file, custom).unwrap();
    w.site_snapshot("Imported").unwrap();
    let backup = w.site_snapshots().unwrap().remove(0);
    let site = w.cfg.current().clone();
    w.remove(site.id.clone()).unwrap();
    w.cfg.settings.mysql_port = 13308;
    w.save_project(site).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), custom);
    fs::write(&file, "changed").unwrap();
    w.site_restore(&backup.id).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), custom);
    assert!(w.snapshot().cms_warning.is_none());
}

#[test]
#[ignore = "requires an unlocked credential store for an isolated site"]
fn staged_restore_follows_defaults_and_warns_once_for_custom_connections() {
    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if let Ok(entry) = vault::entry(&self.0, Engine::MySql) {
                let _ = entry.delete_credential();
            }
        }
    }
    let (_tmp, mut w, root) = project();
    let id = w.cfg.selected.clone();
    let _cleanup = Cleanup(id.clone());
    let db = vault::access(&id, Engine::MySql, 13306, &w.work().join("mysql"))
        .unwrap()
        .project;
    w.cfg.settings.mysql_port = 13306;
    let site = w.cfg.projects.iter_mut().find(|p| p.id == id).unwrap();
    site.template = Some(TemplateId::Wordpress);
    site.mysql = true;
    let file = root.join("wp-config.php");
    let connection = format!(
        "<?php\ndefine('DB_NAME', '{}');\ndefine('DB_USER', '{}');\ndefine('DB_PASSWORD', '{}');\ndefine('DB_HOST', '127.0.0.1:13306');\n",
        db.database, db.user, db.password
    );
    fs::write(&file, &connection).unwrap();
    w.site_snapshot("Original").unwrap();
    let backup = w.site_snapshots().unwrap().remove(0);
    let mut settings = w.cfg.settings.clone();
    settings.mysql_port = 13308;
    w.save_settings(settings).unwrap();
    w.site_restore(&backup.id).unwrap();
    assert!(fs::read_to_string(&file)
        .unwrap()
        .contains("127.0.0.1:13308"));
    assert!(w.snapshot().cms_warning.is_none());
    let saved = w
        .site_dir()
        .unwrap()
        .join(&backup.id)
        .join("files/wp-config.php");
    assert!(fs::read_to_string(saved).unwrap() == connection);
    let custom = connection.replace("127.0.0.1", "custom.example");
    fs::write(&file, &custom).unwrap();
    w.site_snapshot("Custom").unwrap();
    let backup = w
        .site_snapshots()
        .unwrap()
        .into_iter()
        .find(|s| s.name == "Custom")
        .unwrap();
    fs::write(&file, "edited").unwrap();
    w.site_restore(&backup.id).unwrap();
    assert!(fs::read_to_string(&file).unwrap() == custom);
    assert!(w.snapshot().cms_warning.unwrap().contains("13308"));
    assert!(w.snapshot().cms_warning.is_none());
    let project = w.cfg.current().clone();
    w.remove(id).unwrap();
    w.save_project(project).unwrap();
    assert!(fs::read_to_string(&file).unwrap() == custom);
    assert!(w.snapshot().cms_warning.unwrap().contains("13308"));
    assert!(w.snapshot().cms_warning.is_none());
}
