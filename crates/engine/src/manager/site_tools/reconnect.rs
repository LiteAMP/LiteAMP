use super::{fs, Manager, Path, Project};
use crate::config::Config;

impl Manager {
    /// Look up one folder on demand. Archived projects do not travel in the
    /// normal dashboard snapshot.
    pub(in crate::manager) fn archived_project(&self, root: &str) -> Option<&Project> {
        if self.cfg.archived.is_empty() || !Path::new(root).is_absolute() {
            return None;
        }
        let real = fs::canonicalize(root).ok()?;
        // Most folder picker selections have the original spelling. Avoid
        // opening unrelated archived paths (including offline volumes).
        if let Some(project) = self.cfg.archived.iter().find(|p| p.root == root) {
            return Some(project);
        }
        self.cfg
            .archived
            .iter()
            .find(|p| fs::canonicalize(&p.root).is_ok_and(|path| path == real))
    }

    pub(in crate::manager) fn reattach_project(
        &self,
        cfg: &mut Config,
        p: &mut Project,
        real: &Path,
    ) -> Result<bool, String> {
        let implicit = p.id.is_empty();
        let Some(index) = cfg.archived.iter().position(|old| {
            if implicit {
                fs::canonicalize(&old.root).is_ok_and(|path| path == real)
            } else {
                old.id == p.id
            }
        }) else {
            return Ok(false);
        };
        let old = cfg.archived.remove(index);
        if implicit {
            // Clients that have not previewed the archive send wizard
            // defaults. The matching ID signals an explicitly edited form.
            p.mysql = old.mysql;
            p.mariadb = old.mariadb;
            p.mysql_port = old.mysql_port;
            p.postgresql = old.postgresql;
            p.postgres_port = old.postgres_port;
            p.php_runtime = p.php_runtime.take().or(old.php_runtime);
        } else {
            if !fs::canonicalize(&old.root).is_ok_and(|path| path == real) {
                return Err(
                    "The saved project folder changed. Choose the original folder again.".into(),
                );
            }
            if p.mariadb != old.mariadb && self.mysql_initialized(&old.id)? {
                return Err(format!("This project already has {} data. To switch engines, export SQL and import it into a new project.", old.mysql_name()));
            }
        }
        p.id = old.id;
        p.template = old.template;
        p.admin_user = old.admin_user;
        Ok(true)
    }
}
