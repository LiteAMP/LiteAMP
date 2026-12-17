use super::*;

impl Manager {
    pub(super) fn assign_clone_ports(&self, p: &mut Project) -> Result<(), String> {
        let s = &self.cfg.settings;
        let mut used = HashSet::new();
        for other in &self.cfg.projects {
            let settings = other.settings(s);
            used.extend([
                other.port,
                other.https_port,
                other.mail_port,
                settings.mysql_port,
                settings.postgres_port,
            ]);
        }
        p.port = claim(&mut used, 8080, true)?;
        p.https_port = claim(&mut used, 8443, true)?;
        p.mail_port = claim(&mut used, 1025, true)?;
        p.mysql_port = Some(claim(&mut used, s.mysql_port, true)?);
        p.postgres_port = Some(claim(&mut used, s.postgres_port, true)?);
        Ok(())
    }

    pub fn clone_site(
        &mut self,
        name: &str,
        location: &str,
        folder: &str,
        host: &str,
    ) -> Result<(), String> {
        self.clone_site_with_progress(name, location, folder, host, &|_| {})
    }

    pub fn clone_site_with_progress(
        &mut self,
        name: &str,
        location: &str,
        folder: &str,
        host: &str,
        notify: &(dyn Fn(SiteProgress) + Sync),
    ) -> Result<(), String> {
        let report = Report(notify);
        report.phase("prepare");
        let root = self.site_root()?;
        let parent = self.project_destination(location, folder)?;
        let dbs = self.site_databases()?;
        let required = targets(&dbs);
        let mut p = self.cfg.current().clone();
        p.id = key();
        p.root = parent
            .join(folder)
            .to_str()
            .ok_or("Choose a UTF-8 destination.")?
            .into();
        p.name = name.trim().into();
        p.host = host.into();
        p.wildcard = false;
        p.aliases.clear();
        p.normalize_hosts();
        self.assign_clone_ports(&mut p)?;
        let mut cfg = self.cfg.clone();
        cfg.selected = p.id.clone();
        cfg.projects.push(p.clone());
        cfg.validate()?;

        let projects = self.home.join("projects");
        private_dir(&projects)?;
        let dumps = tempfile::tempdir_in(&projects).map_err(err)?;
        let site = reserve(&parent, folder)?;
        self.check_root(&p)?;
        let old_db = self.paused_site(&dbs, report, |w| {
            files::tree(&root, site.path(), "copy", report, None)?;
            for &db in &dbs {
                let export = report.database("export", w.database_label(db));
                w.dump_site_db_progress(db, &sql(dumps.path(), db), &export)?;
            }
            required.mysql.then(|| w.credentials(MYSQL)).transpose()
        })?;

        let work = reserve(&projects, &p.id)?;
        let mut entries = Vec::new();
        for db in &dbs {
            let entry = vault::entry(
                &p.id,
                if *db == MYSQL {
                    Engine::MySql
                } else {
                    Engine::Postgres
                },
            )?;
            if !matches!(entry.get_password(), Err(keyring::Error::NoEntry)) {
                return Err("Unable to reserve credentials for the clone. Check your system credential store.".into());
            }
            entries.push(entry);
        }

        // Keep the provisional selection in memory until all resources are
        // ready. Start database servers only; never execute copied PHP code.
        let original = std::mem::replace(&mut self.cfg, cfg.clone());
        let copy = self.cfg.projects.last_mut().unwrap();
        copy.mysql |= required.mysql;
        copy.postgresql |= required.pg;
        let result = (|| {
            if !dbs.is_empty() {
                report.phase("startDatabase");
            }
            self.start_targets(&p.id, required, None)?;
            for &db in &dbs {
                let load = report.database("import", self.database_label(db));
                self.load_site_db_progress(db, &sql(dumps.path(), db), &load)?;
            }
            report.phase("configure");
            cms::configure(self, &p, old_db.as_ref())?;
            report.phase("save");
            self.stop_targets(&p.id, required)?;
            self.commit(cfg)
        })();
        if let Err(error) = result {
            report.phase("cleanup");
            let stopped = self.stop_targets(&p.id, required);
            self.cfg = original;
            self.logs.remove(&p.id);
            if stopped.is_err() {
                let _ = site.keep();
                let _ = work.keep();
                return Err(format!(
                    "{error} A database did not shut down. The new files were kept at {}.",
                    p.root
                ));
            }
            for item in entries {
                let _ = item.delete_credential();
            }
            let cleanup = work.close();
            if site.close().is_err() || cleanup.is_err() {
                return Err(format!("{error} Check {} for leftover files.", p.root));
            }
            return Err(error);
        }
        let _ = site.keep();
        let _ = work.keep();
        self.record(
            "LiteAMP",
            "Clone created. Review custom configuration before starting.",
        );
        Ok(())
    }
}
