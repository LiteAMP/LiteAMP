//! Full-site backups use logical dumps so clones never share server data files.
use super::{templates::reserve, Manager, ServiceId, Targets};
use crate::{
    config::{private_dir, write_atomic},
    db::Engine,
    discovery::ProjectPorts,
    vault, Project,
};
use files::Fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

mod clone;
pub(super) mod cms;
mod files;
mod reconnect;
#[cfg(test)]
mod tests;

// Progress belongs to one command. Never attach absolute paths, SQL,
// credentials or file contents to an event.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteProgress {
    pub phase: &'static str,
    pub database: &'static str,
    pub folder: String,
    pub files: u64,
    pub total_files: u64,
    pub bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Copy)]
struct Report<'a>(&'a (dyn Fn(SiteProgress) + Sync));

impl<'a> Report<'a> {
    fn phase(self, phase: &'static str) {
        (self.0)(SiteProgress {
            phase,
            ..Default::default()
        });
    }
    fn database(self, phase: &'static str, database: &'static str) -> impl Fn(u64, u64) + 'a {
        move |bytes, total_bytes| {
            (self.0)(SiteProgress {
                phase,
                database,
                bytes,
                total_bytes,
                ..Default::default()
            })
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct SiteSnapshot {
    pub id: String,
    pub name: String,
    pub created: u64,
    pub size: u64,
    pub files: u64,
    pub databases: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u8,
    project_id: String,
    root: PathBuf,
    info: SiteSnapshot,
    tree: Fingerprint,
    dumps: Vec<(ServiceId, Fingerprint)>,
    mariadb: bool,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn key() -> String {
    Uuid::new_v4().simple().to_string()
}
fn valid(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
fn sql(dir: &Path, id: ServiceId) -> PathBuf {
    dir.join(format!("{}.sql", id.folder()))
}
const MYSQL: ServiceId = ServiceId::Mysql;
const POSTGRES: ServiceId = ServiceId::Postgresql;
const MISMATCH: &str =
    "Snapshot verification failed. Your current files and databases have been left in place.";

fn targets(ids: &[ServiceId]) -> Targets {
    Targets {
        web: false,
        mysql: ids.contains(&MYSQL),
        pg: ids.contains(&POSTGRES),
    }
}

impl Manager {
    pub(super) fn report_cms_warning(&mut self, warning: Option<String>) {
        if let Some(message) = warning {
            self.record("LiteAMP", message.clone());
            self.pending_cms_warning = Some(message);
        }
    }

    fn database_label(&self, id: ServiceId) -> &'static str {
        if id == MYSQL {
            self.cfg.current().mysql_name()
        } else {
            id.name()
        }
    }

    pub fn require_current_project(&self, id: &str) -> Result<(), String> {
        if self.cfg.selected != id {
            return Err("The active project changed. Reopen the tools for this project.".into());
        }
        Ok(())
    }

    fn site_dir(&self) -> Result<PathBuf, String> {
        let mut dir = self.home.clone();
        for name in ["projects", &self.cfg.selected, "site-snapshots"] {
            dir.push(name);
            private_dir(&dir)?;
            if !files::plain(&dir)?.is_dir() {
                return Err("Invalid snapshot folder.".into());
            }
        }
        Ok(dir)
    }

    fn site_root(&self) -> Result<PathBuf, String> {
        let p = self.cfg.current();
        files::plain(Path::new(&p.root))?;
        let root = self.check_root(p)?;
        for other in self
            .cfg
            .projects
            .iter()
            .chain(&self.cfg.archived)
            .filter(|other| other.id != p.id)
        {
            if let Ok(path) = fs::canonicalize(&other.root) {
                if path.starts_with(&root) || root.starts_with(path) {
                    return Err(format!(
                        "The document root overlaps with {}. Use separate folders for site tools.",
                        other.name
                    ));
                }
            }
        }
        Ok(root)
    }

    fn site_manifest(&self, dir: &Path, id: &str) -> Result<Manifest, String> {
        if !valid(id) {
            return Err("Invalid snapshot identifier.".into());
        }
        let backup = dir.join(id);
        files::plain(&backup)?;
        let path = backup.join("manifest.json");
        if files::plain(&path)?.len() > 128 * 1024 {
            return Err(MISMATCH.into());
        }
        let m: Manifest =
            serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(|_| MISMATCH)?;
        if !matches!(m.version, 1 | 2)
            || m.project_id != self.cfg.selected
            || m.info.id != id
            || m.dumps.len() > 2
            || m.dumps
                .iter()
                .any(|(db, _)| !matches!(*db, MYSQL | POSTGRES))
            || (m.dumps.len() == 2 && m.dumps[0].0 == m.dumps[1].0)
        {
            return Err(MISMATCH.into());
        }
        Ok(m)
    }

    pub fn site_snapshots(&self) -> Result<Vec<SiteSnapshot>, String> {
        let dir = self.site_dir()?;
        let mut list = Vec::new();
        for item in fs::read_dir(&dir).map_err(err)? {
            let id = item.map_err(err)?.file_name();
            if let Some(id) = id.to_str().filter(|s| valid(s)) {
                // One damaged manifest must not block healthy recovery points.
                if let Ok(manifest) = self.site_manifest(&dir, id) {
                    list.push(manifest.info);
                }
            }
        }
        list.sort_by_key(|item| std::cmp::Reverse(item.created));
        Ok(list)
    }

    pub fn site_delete_snapshot(&self, id: &str) -> Result<(), String> {
        let dir = self.site_dir()?;
        self.site_manifest(&dir, id)?;
        fs::remove_dir_all(dir.join(id)).map_err(err)
    }

    // Include initialized databases even if they're currently disabled.
    // Refuse an inaccessible data folder instead of silently omitting it.
    fn site_databases(&self) -> Result<Vec<ServiceId>, String> {
        let mut ids = Vec::new();
        for id in [MYSQL, POSTGRES] {
            let path = self.work().join(id.folder()).join("data");
            if path.try_exists().map_err(err)? {
                if !files::plain(&path)?.is_dir() {
                    return Err("Invalid database data folder.".into());
                }
                ids.push(id);
            }
        }
        Ok(ids)
    }

    // Run with only this project's web server paused. Never persist a
    // temporary database enablement. Other projects keep their listeners.
    pub(super) fn paused<T>(
        &mut self,
        dbs: &[ServiceId],
        run: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        self.paused_site(dbs, Report(&|_| {}), run)
    }

    fn paused_site<T>(
        &mut self,
        dbs: &[ServiceId],
        report: Report<'_>,
        run: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        report.phase("pause");
        self.reconcile();
        let id = self.cfg.selected.clone();
        self.require_shutdown_complete(Some(&id))?;
        let previous = self.targets(&id);
        let needed = targets(dbs);
        if previous.web {
            self.stop_targets(
                &id,
                Targets {
                    web: true,
                    ..Targets::default()
                },
            )?;
        }
        let original = self.cfg.clone();
        let p = self.cfg.projects.iter_mut().find(|p| p.id == id).unwrap();
        p.mysql |= needed.mysql;
        p.postgresql |= needed.pg;
        let result = self
            .start_targets(&id, needed, None)
            .and_then(|()| run(self));
        report.phase("resume");
        self.cfg = original;
        let stop = self.stop_targets(
            &id,
            Targets {
                web: false,
                mysql: !previous.mysql,
                pg: !previous.pg,
            },
        );
        let resume = self.start_targets(&id, previous, None);
        if let Err(error) = stop.and(resume) {
            let status = result
                .err()
                .unwrap_or_else(|| "Site operation completed.".into());
            return Err(format!(
                "{status} Could not resume the previous services. {error}"
            ));
        }
        result
    }

    fn capture(
        &mut self,
        root: &Path,
        dbs: &[ServiceId],
        dir: &Path,
        name: &str,
        report: Report<'_>,
        phase: &'static str,
    ) -> Result<PathBuf, String> {
        let stage = tempfile::tempdir_in(dir).map_err(err)?;
        let files = stage.path().join("files");
        fs::create_dir(&files).map_err(err)?;
        let tree = files::tree(root, &files, phase, report, None)?;
        let mut dumps = Vec::new();
        let mut size = tree.size;
        let mut databases = Vec::new();
        for &id in dbs {
            let path = sql(stage.path(), id);
            let label = self.database_label(id);
            self.dump_site_db_progress(id, &path, &report.database("export", label))?;
            let fingerprint = files::checked_sql(&path, &report.database("checkDatabase", label))?;
            size += fingerprint.size;
            dumps.push((id, fingerprint));
            databases.push(label.to_owned());
        }
        report.phase("save");
        let id = key();
        let destination = dir.join(&id);
        let info = SiteSnapshot {
            id,
            name: name.to_owned(),
            created: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(err)?
                .as_secs(),
            size,
            files: tree.files,
            databases,
        };
        let manifest = Manifest {
            version: 2,
            project_id: self.cfg.selected.clone(),
            root: root.to_owned(),
            info,
            tree,
            dumps,
            mariadb: self.cfg.current().mariadb,
        };
        write_atomic(
            &stage.path().join("manifest.json"),
            &serde_json::to_vec(&manifest).map_err(err)?,
        )?;
        fs::rename(stage.path(), &destination).map_err(err)?;
        let _ = stage.keep();
        Ok(destination)
    }

    pub fn site_snapshot(&mut self, name: &str) -> Result<(), String> {
        self.site_snapshot_with_progress(name, &|_| {})
    }

    pub fn site_snapshot_with_progress(
        &mut self,
        name: &str,
        notify: &(dyn Fn(SiteProgress) + Sync),
    ) -> Result<(), String> {
        let report = Report(notify);
        report.phase("prepare");
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err("Enter a snapshot name with 1–80 characters.".into());
        }
        let root = self.site_root()?;
        let dir = self.site_dir()?;
        let dbs = self.site_databases()?;
        self.paused_site(&dbs, report, |w| {
            w.capture(&root, &dbs, &dir, name, report, "copy")
                .map(|_| ())
        })?;
        self.record("LiteAMP", "Full-site snapshot saved.");
        Ok(())
    }

    pub fn site_restore(&mut self, key: &str) -> Result<(), String> {
        self.site_restore_with_progress(key, &|_| {})
    }

    pub fn site_restore_with_progress(
        &mut self,
        key: &str,
        notify: &(dyn Fn(SiteProgress) + Sync),
    ) -> Result<(), String> {
        let report = Report(notify);
        report.phase("prepare");
        let root = self.site_root()?;
        let dir = self.site_dir()?;
        let manifest = self.site_manifest(&dir, key)?;
        if root != manifest.root {
            return Err("The document root changed. Restore the original project location before restoring this snapshot.".into());
        }
        let from = dir.join(key);
        let dbs = self.site_databases()?;
        for (db, fingerprint) in &manifest.dumps {
            if !dbs.contains(db) || (*db == MYSQL && manifest.mariadb != self.cfg.current().mariadb)
            {
                return Err(
                    "The original database is unavailable. Check this project's database settings."
                        .into(),
                );
            }
            let check = report.database("checkDatabase", self.database_label(*db));
            if &files::checked_sql(&sql(&from, *db), &check)? != fingerprint {
                return Err(MISMATCH.into());
            }
        }
        // Stage on the same volume so the switch needs only directory renames.
        let stage = tempfile::Builder::new()
            .prefix(".liteamp-restore-")
            .tempdir_in(root.parent().ok_or("Invalid site location.")?)
            .map_err(err)?;
        let next = stage.path().join("next");
        let prior = stage.path().join("prior");
        fs::create_dir(&next).map_err(err)?;
        if files::tree(
            &from.join("files"),
            &next,
            "verify",
            report,
            Some((&manifest.tree, manifest.version)),
        )? != manifest.tree
        {
            return Err(MISMATCH.into());
        }
        // Verify the original fingerprint first. Retarget the staged copy
        // only, before pausing services or importing the first database.
        let site = self.cfg.current();
        let port = site.mysql_port.unwrap_or(self.cfg.settings.mysql_port);
        let mut cms_warning = None;
        if let Some(change) = cms::prepare_recovery(site, &next, port, &mut cms_warning) {
            change
                .apply()
                .map_err(|e| format!("Could not update the restored database connection. {e}"))?;
        }
        fs::set_permissions(&next, files::plain(&root)?.permissions()).map_err(err)?;
        self.paused_site(&dbs, report, |w| {
            if w.site_root()? != root {
                return Err(MISMATCH.into());
            }
            let safety = w.capture(&root, &dbs, &dir, "Before site restore", report, "safety")?;
            let mut changed = Vec::new();
            let mut moved = false;
            let result = (|| {
                for (db, _) in &manifest.dumps {
                    changed.push(*db);
                    let load = report.database("restore", w.database_label(*db));
                    w.load_site_db_progress(*db, &sql(&from, *db), &load)?;
                }
                // Keep the existing root in place during the potentially slow
                // SQL load. Only the two final renames switch the website.
                report.phase("save");
                fs::rename(&root, &prior).map_err(|e| {
                    format!("Close programs using the project folder and retry. {e}")
                })?;
                moved = true;
                fs::rename(&next, &root).map_err(err)
            })();
            if let Err(cause) = result {
                let mut errors = vec![cause];
                if moved {
                    if let Err(e) = fs::rename(&prior, &root) {
                        let held = stage.keep();
                        errors.push(format!(
                            "Original files retained at {}. {e}",
                            held.join("prior").display()
                        ));
                    }
                }
                for db in changed {
                    let load = report.database("rollback", w.database_label(db));
                    if let Err(e) = w.load_site_db_progress(db, &sql(&safety, db), &load) {
                        errors.push(format!(
                            "Database rollback failed. Recover from the safety snapshot. {e}"
                        ));
                    }
                }
                if errors.len() == 1 {
                    errors.push("The previous site was restored.".into())
                }
                return Err(errors.join(" "));
            }
            report.phase("cleanup");
            stage
                .close()
                .map_err(|e| format!("Site restored. Could not clean up temporary files. {e}"))
        })?;
        self.record("LiteAMP", "Site restored. A safety snapshot was saved.");
        self.report_cms_warning(cms_warning);
        Ok(())
    }
}
