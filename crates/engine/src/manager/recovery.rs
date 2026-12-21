//! Keep ownership of a database whose startup failed before it could join
//! the project's running services. Only the regular monitor retries shutdown.
use super::{DbServer, Manager, Project, ServiceId};

pub(super) struct PendingShutdown {
    pub(super) project: String,
    pub(super) service: ServiceId,
    pub(super) source: &'static str,
    pub(super) server: DbServer,
    pub(super) message: String,
}

impl Manager {
    pub(super) fn require_shutdown_complete(&self, project: Option<&str>) -> Result<(), String> {
        match self
            .recovering
            .iter()
            .find(|pending| project.is_none_or(|id| pending.project == id))
        {
            Some(pending) => Err(pending.message.clone()),
            None => Ok(()),
        }
    }

    pub(super) fn rollback_databases(
        &mut self,
        id: &str,
        mysql: Option<DbServer>,
        pg: Option<DbServer>,
        mut reason: String,
    ) -> String {
        for (service, staged) in [(ServiceId::Mysql, mysql), (ServiceId::Postgresql, pg)] {
            let Some(mut server) = staged else { continue };
            if server.stop().is_err() && server.is_running() {
                let pending = self.retain_shutdown(id, service, server);
                reason.push(' ');
                reason.push_str(&pending.message);
            }
        }
        reason
    }

    fn retain_shutdown(
        &mut self,
        id: &str,
        service: ServiceId,
        server: DbServer,
    ) -> &PendingShutdown {
        let project = self.cfg.project(id).ok();
        let name = project.map_or(id, |p| &p.name);
        let source = match service {
            ServiceId::Mysql => project.map_or("MySQL", Project::mysql_name),
            _ => service.name(),
        };
        self.recovering.push(PendingShutdown {
            project: id.to_owned(),
            service,
            source,
            server,
            message: format!(
                "Waiting for {source} in {name} to shut down safely. Keep LiteAMP open and retry after shutdown completes."
            ),
        });
        self.recovering.last().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;
    use std::{
        fs::{self, File},
        path::Path,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn shutdown_keeps_lock_and_blocks_quit_and_install_until_exit() {
        const PATH: &str = "LITEAMP_TEST_PENDING_SHUTDOWN";
        if let Some(file) = std::env::var_os(PATH) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !Path::new(&file).exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let mut manager = Manager::open(scratch.path().join("workspace")).unwrap();
        let site = manager.cfg.current().clone();
        let lock_path = scratch.path().join("instance.lock");
        let lock = File::create_new(&lock_path).unwrap();
        fs2::FileExt::try_lock_exclusive(&lock).unwrap();
        let probe = File::options()
            .read(true)
            .write(true)
            .open(lock_path)
            .unwrap();
        let finished = scratch.path().join("exit");
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "manager::recovery::tests::shutdown_keeps_lock_and_blocks_quit_and_install_until_exit"])
            .env(PATH, &finished)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let server = DbServer::test_child(child, Some(lock));
        // Windows models the original failure before the MySQLShutdown event
        // exists. On Unix model the interval after sending SIGTERM.
        #[cfg(windows)]
        assert!(manager
            .rollback_databases(&site.id, Some(server), None, "Startup failed.".into())
            .contains(&site.name));
        #[cfg(unix)]
        manager.retain_shutdown(&site.id, ServiceId::Mysql, server);
        assert!(manager.running() && manager.monitor_needed());
        assert!(!manager.poll_services());
        assert!(manager.stop_all().unwrap_err().contains(&site.name));
        assert!(manager
            .install_app_update(|| panic!("unexpected installer"))
            .is_err());
        assert!(fs2::FileExt::try_lock_exclusive(&probe).is_err());
        let snapshot = manager.snapshot();
        let service = snapshot
            .services
            .iter()
            .find(|s| s.id == ServiceId::Mysql)
            .unwrap();
        assert!(!service.running);
        assert!(service.recovering);
        assert!(service.issue.as_ref().unwrap().contains(&site.name));
        assert!(manager.save_project_ports(site.clone()).is_err());
        assert!(manager
            .control(Action::Start, Some(ServiceId::Mysql), None)
            .unwrap_err()
            .contains(&site.name));
        fs::write(finished, []).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !manager.poll_services() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!manager.running() && !manager.monitor_needed());
        assert!(!manager.snapshot().services.iter().any(|s| s.recovering));
        fs2::FileExt::try_lock_exclusive(&probe).unwrap();
        manager.stop_all().unwrap();
        let mut installed = false;
        manager
            .install_app_update(|| {
                installed = true;
                Ok(())
            })
            .unwrap();
        assert!(installed);
    }
}
