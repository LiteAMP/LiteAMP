//! Project ports override workspace defaults. Treat changes to the effective
//! endpoint, the managed CMS connection and running services as one operation.
use super::{site_tools::cms, Config, Manager, Project, Targets};
use crate::TemplateId;

fn managed(site: &Project) -> bool {
    matches!(
        site.template,
        Some(TemplateId::Joomla | TemplateId::Wordpress)
    )
}

impl Manager {
    /// Only take the port choices from the editor. A stale form must not
    /// replace paths, versions or other settings while services are running.
    pub fn save_project_ports(&mut self, project: Project) -> Result<(), String> {
        self.reconcile();
        let id = &project.id;
        self.require_shutdown_complete(Some(id))?;
        let current = self.cfg.project(id)?;
        let before = current.settings(&self.cfg.settings);
        let mut next = self.cfg.clone();
        let site = next
            .projects
            .iter_mut()
            .find(|p| p.id == *id)
            .ok_or("Project not found.")?;
        site.mysql_port = project.mysql_port;
        site.postgres_port = project.postgres_port;
        let after = site.settings(&next.settings);
        let running = self.targets(id);
        let mysql = running.mysql && before.mysql_port != after.mysql_port;
        let pg = running.pg && before.postgres_port != after.postgres_port;
        let restart = (mysql || pg).then_some((
            id.as_str(),
            Targets {
                web: running.web,
                mysql,
                pg,
            },
        ));
        self.commit_ports(next, restart)?;
        self.record_for(id, "LiteAMP", "Project database ports saved.");
        Ok(())
    }

    /// Explicit repair for sites created before automatic port updates.
    pub fn sync_cms_port(&mut self, id: &str) -> Result<(), String> {
        self.require_current_project(id)?;
        self.require_shutdown_complete(Some(id))?;
        let p = self.cfg.project(id)?;
        if !managed(p) {
            return Err("Only Joomla and WordPress sites created by LiteAMP can be synced.".into());
        }
        self.check_root(p)?;
        let port = p.mysql_port.unwrap_or(self.cfg.settings.mysql_port);
        let message = match cms::prepare_port_change(p, port)? {
            Some(change) => {
                change.apply()?;
                format!("Updated the site's database connection to port {port}.")
            }
            None => format!("The site already uses database port {port}."),
        };
        self.record("LiteAMP", message);
        Ok(())
    }

    pub(super) fn commit_ports(
        &mut self,
        next: Config,
        restart: Option<(&str, Targets)>,
    ) -> Result<(), String> {
        self.commit_project_changes(next, restart, None)
    }

    // A confirmed "Stop & save" or removal should leave the site stopped
    // only on success. Validate the entire change before interrupting it.
    pub(super) fn commit_stopping(&mut self, next: Config, id: &str) -> Result<(), String> {
        self.commit_project_changes(next, None, Some(id))
    }

    fn commit_project_changes(
        &mut self,
        next: Config,
        restart: Option<(&str, Targets)>,
        stop: Option<&str>,
    ) -> Result<(), String> {
        next.validate()?;
        let mut changes = Vec::new();
        let mut cms_warning = None;
        for p in next.projects.iter().filter(|p| managed(p)) {
            let port = p.mysql_port.unwrap_or(next.settings.mysql_port);
            // A removed site can miss any number of workspace port changes.
            // Check its actual connection even when it inherits both defaults.
            let change = if let Ok(previous) = self.cfg.project(&p.id) {
                if previous.mysql_port.unwrap_or(self.cfg.settings.mysql_port) == port {
                    continue;
                }
                self.check_root(p)
                    .and_then(|_| cms::prepare_port_change(p, port))
                    .map_err(|e| format!("Cannot update the database port for {}. {e}", p.name))?
            } else if self.cfg.archived.iter().any(|old| old.id == p.id) {
                self.check_root(p)?;
                cms::prepare_recovery(p, p.root.as_ref(), port, &mut cms_warning)
            } else {
                continue;
            };
            if let Some(change) = change {
                changes.push((p.id.clone(), p.name.clone(), change));
            }
        }

        if let Some((id, targets)) = restart {
            let old = self.cfg.project(id)?.settings(&self.cfg.settings);
            let site = next.project(id)?;
            let new = site.settings(&next.settings);
            // Catch occupied or OS-reserved ports before interrupting a live
            // site. A swap between its own two listeners is safe after stop.
            if targets.mysql && !(targets.pg && new.mysql_port == old.postgres_port) {
                crate::db::wait_for_port(site.mysql_name(), new.mysql_port)?;
            }
            if targets.pg && !(targets.mysql && new.postgres_port == old.mysql_port) {
                crate::db::wait_for_port("PostgreSQL", new.postgres_port)?;
            }
        }

        let affected = restart
            .or_else(|| stop.and_then(|id| self.stacks.get(id).map(|stack| (id, stack.targets()))));
        let mut applied = 0;
        let result = (|| {
            if let Some((id, targets)) = affected {
                self.stop_targets(id, targets)?;
            }
            for (_, name, change) in &changes {
                change
                    .apply()
                    .map_err(|e| format!("Could not update {name}. {e}"))?;
                applied += 1;
            }
            let Some((id, targets)) = restart else {
                return self.commit(next);
            };
            let saved = std::mem::replace(&mut self.cfg, next);
            let result = self
                .start_targets(id, targets, None)
                .and_then(|_| self.cfg.persist(&self.home));
            if let Err(mut error) = result {
                if let Err(reason) = self.stop_targets(id, targets) {
                    error.push_str(&format!(" Could not stop the new services. {reason}"));
                }
                self.cfg = saved;
                return Err(error);
            }
            Ok(())
        })();
        if let Err(mut error) = result {
            for (_, name, change) in changes[..applied].iter().rev() {
                if let Err(reason) = change.rollback() {
                    error.push_str(&format!(
                        " Check the database connection in {name}. {reason}"
                    ));
                }
            }
            if let Some((id, targets)) = affected {
                if let Err(reason) = self.start_targets(id, targets, None) {
                    error.push_str(&format!(
                        " Could not resume the previous services. {reason}"
                    ));
                }
            }
            return Err(error);
        }
        for (id, _, _) in changes {
            self.record_for(&id, "LiteAMP", "Updated the site's database connection.");
        }
        self.report_cms_warning(cms_warning);
        Ok(())
    }
}
