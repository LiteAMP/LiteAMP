use crate::{
    config::{free, private_dir, Config, LaunchPreferences, Project, Settings},
    db::{DbConfig, DbServer, Engine},
    mail::{Inbox, MailMessage, MailServer, MailSummary},
    vault::{self, Credentials},
    web::{TlsConfig, WebConfig, WebServer},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
pub(crate) mod database_tools;
mod php_extensions;
mod ports;
mod recovery;
#[cfg(test)]
mod service_tests;
pub(crate) mod site_tools;
pub(crate) mod templates;

#[derive(Copy, Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceId {
    Apache,
    Php,
    Mysql,
    Postgresql,
}

#[derive(Copy, Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Serialize)]
pub struct Log {
    pub at: u64,
    pub source: &'static str,
    pub text: String,
}
#[derive(Serialize)]
pub struct Service {
    pub id: ServiceId,
    pub running: bool,
    pub recovering: bool,
    pub missing: bool,
    pub port: Option<u16>,
    pub version: String,
    pub issue: Option<String>,
}
#[derive(Serialize)]
pub struct RunningProject {
    pub id: String,
    pub web: bool,
    pub mysql: bool,
    pub postgresql: bool,
}

#[derive(Serialize)]
pub struct Snapshot {
    #[serde(rename = "mysqlInitialized")]
    pub mysql_initialized: bool,
    #[serde(rename = "discoveryRoot")]
    pub discovery_root: String,
    #[serde(rename = "runningProjects")]
    pub running_projects: Vec<RunningProject>,
    #[serde(rename = "phpVersions")]
    pub php_versions: Vec<crate::PhpVersion>,
    pub projects: Vec<Project>,
    pub selected: String,
    pub settings: Settings,
    pub launch: LaunchPreferences,
    #[serde(rename = "launchError")]
    pub launch_error: Option<String>,
    #[serde(rename = "cmsWarning", skip_serializing_if = "Option::is_none")]
    pub cms_warning: Option<String>,
    pub services: Vec<Service>,
    pub logs: Vec<Log>,
    pub alternative: Option<u16>,
    #[serde(rename = "httpsIssue")]
    pub https_issue: Option<String>,
    #[serde(rename = "webSetup")]
    pub web_setup: Option<String>,
    #[serde(rename = "mailRunning")]
    pub mail_running: bool,
    #[serde(rename = "mailCount")]
    pub mail_count: usize,
    #[serde(rename = "latestMailId")]
    pub latest_mail_id: Option<String>,
    pub platform: &'static str,
    pub tray: bool,
}

impl ServiceId {
    pub fn name(self) -> &'static str {
        match self {
            Self::Apache => "Apache",
            Self::Php => "PHP",
            Self::Mysql => "MySQL",
            Self::Postgresql => "PostgreSQL",
        }
    }
    pub fn folder(self) -> &'static str {
        match self {
            Self::Apache => "apache",
            Self::Php => "php",
            Self::Mysql => "mysql",
            Self::Postgresql => "postgresql",
        }
    }
    pub fn path(self, s: &Settings) -> &str {
        match self {
            Self::Apache => &s.httpd,
            Self::Php => &s.php,
            Self::Mysql => &s.mysqld,
            Self::Postgresql => &s.postgres,
        }
    }
    pub fn set_path(self, s: &mut Settings, path: String) {
        match self {
            Self::Apache => s.httpd = path,
            Self::Php => s.php = path,
            Self::Mysql => s.mysqld = path,
            Self::Postgresql => s.postgres = path,
        }
    }
    pub const ALL: [Self; 4] = [Self::Apache, Self::Php, Self::Mysql, Self::Postgresql];
}

pub(crate) fn known_version(path: &str) -> String {
    for part in Path::new(path).ancestors().skip(1).take(4) {
        let Some(name) = part.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        for token in name.split(|c: char| !c.is_ascii_digit() && c != '.') {
            if token.contains('.')
                && token
                    .split('.')
                    .all(|n| !n.is_empty() && n.parse::<u32>().is_ok())
            {
                return token.to_string();
            }
        }
    }
    "—".into()
}

#[derive(Clone, Copy, Default)]
struct Targets {
    web: bool,
    mysql: bool,
    pg: bool,
}

#[derive(Default)]
struct Stack {
    web: Option<WebServer>,
    smtp: Option<MailServer>,
    latest_mail: Option<String>,
    mysql: Option<DbServer>,
    pg: Option<DbServer>,
}

impl Stack {
    fn targets(&self) -> Targets {
        Targets {
            web: self.web.is_some(),
            mysql: self.mysql.is_some(),
            pg: self.pg.is_some(),
        }
    }
    fn active(&self) -> bool {
        self.web.is_some() || self.mysql.is_some() || self.pg.is_some() || self.smtp.is_some()
    }
}

pub struct Manager {
    pub(crate) home: PathBuf,
    pub(crate) cfg: Config,
    stacks: HashMap<String, Stack>,
    recovering: Vec<recovery::PendingShutdown>,
    pending_service_change: bool,
    router: crate::router::Router,
    inboxes: VecDeque<(String, Inbox)>,
    logs: HashMap<String, VecDeque<Log>>,
    launch_handled: bool,
    launch_error: Option<String>,
    pending_cms_warning: Option<String>,
    pub tray: bool,
    _instance: fs::File,
}

impl Manager {
    pub fn open(home: PathBuf) -> Result<Self, String> {
        if !home.is_absolute() {
            return Err("Choose an absolute LiteAMP data directory.".into());
        }
        private_dir(&home)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join(".instance"))
            .map_err(|e| e.to_string())?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .map_err(|_| "This LiteAMP workspace is already open.")?;
        let cfg = Config::load(&home)?;
        let mut m = Self {
            home,
            cfg,
            stacks: HashMap::new(),
            recovering: Vec::new(),
            pending_service_change: false,
            router: Default::default(),
            inboxes: VecDeque::new(),
            logs: HashMap::new(),
            launch_handled: false,
            launch_error: None,
            pending_cms_warning: None,
            tray: false,
            _instance: lock,
        };
        m.record("LiteAMP", "Workspace opened.");
        Ok(m)
    }

    pub(crate) fn record(&mut self, source: &'static str, text: impl Into<String>) {
        self.record_for(&self.cfg.selected.clone(), source, text)
    }

    fn record_for(&mut self, id: &str, source: &'static str, text: impl Into<String>) {
        let events = self.logs.entry(id.to_owned()).or_default();
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        events.push_front(Log {
            source,
            text: text.into(),
            at,
        });
        events.truncate(250);
    }

    pub fn running(&self) -> bool {
        !self.stacks.is_empty() || !self.recovering.is_empty()
    }

    fn targets(&self, id: &str) -> Targets {
        self.stacks.get(id).map(Stack::targets).unwrap_or_default()
    }

    fn inbox_for(&self, id: &str) -> Option<&Inbox> {
        self.inboxes
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, inbox)| inbox)
    }

    fn inbox(&self) -> Option<&Inbox> {
        self.inbox_for(&self.cfg.selected)
    }

    // Keep all live inboxes reachable, plus at most four inactive ones.
    fn prune_inboxes(&mut self) {
        let mut idle = 0;
        self.inboxes.retain(|(id, _)| {
            if self.stacks.get(id).is_some_and(|s| s.smtp.is_some()) {
                return true;
            }
            idle += 1;
            idle <= 4
        });
    }

    pub fn mail_list(&self) -> Vec<MailSummary> {
        self.inbox().map(Inbox::list).unwrap_or_default()
    }
    pub fn mail_read(&self, id: &str) -> Result<MailMessage, String> {
        self.inbox().ok_or("The inbox is empty.")?.read(id)
    }
    pub fn mail_delete(
        &mut self,
        project_id: &str,
        id: Option<&str>,
    ) -> Result<Vec<MailSummary>, String> {
        if project_id != self.cfg.selected {
            return Err("The selected project changed. Refresh the inbox.".into());
        }
        if let Some(inbox) = self.inbox() {
            inbox.delete(id)?
        }
        Ok(self.mail_list())
    }

    // A snapshot can discover the last exit before the monitor wakes. Keep
    // one notification pending even when there are no more children to poll.
    pub fn monitor_needed(&self) -> bool {
        self.pending_service_change || self.running()
    }

    pub fn poll_services(&mut self) -> bool {
        self.reconcile();
        // The shutdown event or PID file can appear late in recovery. Retry
        // only on the monitor tick, never from a read of the dashboard.
        for pending in &mut self.recovering {
            let _ = pending.server.request_stop();
        }
        let mut changed = std::mem::take(&mut self.pending_service_change);
        for (id, inbox) in &self.inboxes {
            if let Some(stack) = self.stacks.get_mut(id) {
                if stack.smtp.is_some() && inbox.update_latest(&mut stack.latest_mail) {
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn reconcile(&mut self) -> bool {
        let mut events = Vec::new();
        self.recovering.retain_mut(|pending| {
            if pending.server.is_running() {
                return true;
            }
            events.push((
                pending.project.clone(),
                pending.source,
                "Database shutdown complete. You can retry now.",
            ));
            false
        });
        for (id, stack) in &mut self.stacks {
            if stack.web.as_mut().is_some_and(|s| !s.is_running()) {
                stack.web = None;
                stack.smtp = None;
                events.push((
                    id.clone(),
                    "Apache",
                    "The web server exited unexpectedly. Check the runtime settings and error log.",
                ));
            }
            if stack.smtp.as_ref().is_some_and(|s| !s.is_running()) {
                // Don't allow PHP to deliver to a process taking over the SMTP port.
                stack.smtp = None;
                stack.web = None;
                events.push((
                    id.clone(),
                    "Mail",
                    "SMTP capture stopped unexpectedly. The web server was stopped too.",
                ));
            }
            for (service, db) in [
                (ServiceId::Mysql, &mut stack.mysql),
                (ServiceId::Postgresql, &mut stack.pg),
            ] {
                if db.as_mut().is_some_and(|s| !s.is_running()) {
                    *db = None;
                    let source = match service {
                        ServiceId::Mysql => {
                            self.cfg.project(id).map_or("MySQL", Project::mysql_name)
                        }
                        _ => service.name(),
                    };
                    events.push((id.clone(), source, "Database process exited unexpectedly."));
                }
            }
        }
        if !events.is_empty() {
            self.pending_service_change = true;
            self.stacks.retain(|_, s| s.active());
            self.prune_inboxes();
            for (id, source, message) in events {
                self.record_for(&id, source, message);
            }
            return true;
        }
        false
    }

    pub fn snapshot(&mut self) -> Snapshot {
        self.reconcile();
        let p = self.cfg.current();
        let active = self.targets(&p.id);
        let s = &p.settings(&self.cfg.settings);
        let mut php_versions = self.php_versions();
        let mut running_projects = Vec::with_capacity(self.stacks.len());
        for project in &self.cfg.projects {
            let Some(stack) = self.stacks.get(&project.id) else {
                continue;
            };
            if let Some(web) = &stack.web {
                let (php, fpm) = match &project.php_runtime {
                    Some(pin) => (&pin.php, &pin.fpm),
                    None => (&self.cfg.settings.php, &self.cfg.settings.fpm),
                };
                if let Some(item) = php_versions.iter_mut().find(|item| item.matches(php, fpm)) {
                    item.version.clone_from(&web.php_version);
                }
            }
            let t = stack.targets();
            running_projects.push(RunningProject {
                id: project.id.clone(),
                web: t.web,
                mysql: t.mysql,
                postgresql: t.pg,
            });
        }
        let mut ports = crate::config::PortProbe::default();
        let conflict = !active.web && !self.router.available_with(p.port, &p.host, &mut ports);
        let services = ServiceId::ALL
            .into_iter()
            .map(|id| {
                let (running, port) = match id {
                    ServiceId::Apache => (active.web, Some(p.port)),
                    ServiceId::Php => (active.web, None),
                    ServiceId::Mysql => (active.mysql, Some(s.mysql_port)),
                    ServiceId::Postgresql => (active.pg, Some(s.postgres_port)),
                };
                let path = id.path(s);
                let installed = Path::new(path).is_file();
                let missing_fpm = id == ServiceId::Php && cfg!(unix) && !Path::new(&s.fpm).is_file();
                let recovery = self.recovering.iter().find(|db| db.project == p.id && db.service == id);
                let issue = if let Some(pending) = recovery {
                    Some(pending.message.clone())
                } else if id == ServiceId::Php && p.php_runtime.as_ref().is_some_and(|runtime| runtime.validate().is_err()) {
                    Some("This project's PHP build is unavailable. Choose another in Project settings.".into())
                } else if !installed {
                    Some(format!(
                        "Set up {} in Settings before starting this service.",
                        if id == ServiceId::Mysql { p.mysql_name() } else { id.name() }
                    ))
                } else if missing_fpm {
                    Some("Select the PHP-FPM executable in Settings.".into())
                } else if id == ServiceId::Apache && !Path::new(&p.root).is_dir() {
                    Some("The document root is missing. Edit the project to locate it.".into())
                } else if id == ServiceId::Apache && !running && p.mail && !ports.free(p.mail_port) {
                    Some(format!("SMTP port {} is busy. Choose a different mail port in Project settings.",p.mail_port))
                } else if !running && matches!(id, ServiceId::Mysql | ServiceId::Postgresql) && port.is_some_and(|n| !ports.free(n)) {
                    Some(format!(
                        "Port {} is busy or reserved. Retry after the other service stops, or edit this project's database port.",
                        port.unwrap()
                    ))
                } else if !running && id == ServiceId::Apache && conflict {
                    Some(format!(
                        "Port {} is busy. Choose another port.",
                        port.unwrap()
                    ))
                } else {
                    None
                };
                Service {
                    id,
                    recovering: recovery.is_some(),
                    version: if id == ServiceId::Php {
                        php_versions.iter().find(|item| item.matches(&s.php, &s.fpm))
                            .map(|v| v.version.clone()).unwrap_or_else(|| crate::php_versions::php_version(path))
                    } else {
                        known_version(path)
                    },
                    running,
                    port,
                    issue,
                    missing: !installed || missing_fpm,
                }
            })
            .collect();
        let (mail_count, latest_mail_id) = self.inbox().map(Inbox::status).unwrap_or_default();
        Snapshot {
            mysql_initialized: self.work().join("mysql/data").exists(),
            discovery_root: self.cfg.discovery_root.clone(),
            projects: self.cfg.projects.clone(),
            selected: p.id.clone(),
            settings: self.cfg.settings.clone(),
            php_versions,
            running_projects,
            launch: self.cfg.launch,
            launch_error: self.launch_error.clone(),
            // Changes return a snapshot under the same lock. Never repeat a
            // restore or reattachment warning on subsequent refreshes.
            cms_warning: self.pending_cms_warning.take(),
            web_setup: self.web_setup(),
            https_issue: if p.https
                && !active.web
                && !self
                    .router
                    .available_with(p.https_port, &p.host, &mut ports)
            {
                Some(format!("HTTPS port {} is busy or restricted. Free the port or edit this project to choose another.",p.https_port))
            } else {
                None
            },
            mail_running: self.stacks.get(&p.id).is_some_and(|s| s.smtp.is_some()),
            mail_count,
            latest_mail_id,
            services,
            alternative: if conflict {
                self.cfg.alternative(&mut ports)
            } else {
                None
            },
            logs: self
                .logs
                .get(&p.id)
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
            platform: env::consts::OS,
            tray: self.tray,
        }
    }

    pub(crate) fn require_stopped(&self) -> Result<(), String> {
        self.require_shutdown_complete(None)?;
        if self.running() {
            Err("Stop the running services before making this change.".into())
        } else {
            Ok(())
        }
    }
    pub(crate) fn commit(&mut self, cfg: Config) -> Result<(), String> {
        cfg.persist(&self.home)?;
        if self.cfg.selected != cfg.selected {
            self.launch_error = None;
        }
        self.cfg = cfg;
        Ok(())
    }

    pub fn launch_preferences(&self) -> LaunchPreferences {
        self.cfg.launch
    }

    /// The shell applies window behavior immediately. Service choices affect the next launch.
    pub fn save_launch(&mut self, launch: LaunchPreferences) -> Result<(), String> {
        let mut cfg = self.cfg.clone();
        cfg.launch = launch;
        self.commit(cfg)?;
        self.record("LiteAMP", "General preferences saved.");
        Ok(())
    }

    /// Called by the desktop shell, never by workspace loading or provisioning.
    /// A failed launch remains recoverable through the normal Start action.
    pub fn start_on_launch(&mut self) -> Result<(), String> {
        if self.launch_handled {
            return Ok(());
        }
        self.launch_handled = true;
        if !self.cfg.launch.start_services {
            return Ok(());
        }
        self.run_action(&self.cfg.selected.clone(), Action::Start, None, None)
            .map_err(|error| {
                let message = format!(
                    "Automatic startup failed for {}. {error}",
                    self.cfg.current().name
                );
                self.launch_error = Some(message.clone());
                self.record("LiteAMP", message.clone());
                message
            })
    }

    pub fn save_settings(&mut self, settings: Settings) -> Result<(), String> {
        self.require_stopped()?;
        settings.validate_paths()?;
        let mut cfg = self.cfg.clone();
        cfg.settings = settings;
        self.commit_ports(cfg, None)?;
        self.record("LiteAMP", "Runtime settings saved.");
        Ok(())
    }
    pub fn select(&mut self, id: String) -> Result<(), String> {
        self.cfg.project(&id)?;
        let mut cfg = self.cfg.clone();
        cfg.selected = id;
        self.commit(cfg)?;
        self.record("LiteAMP", "Project selected.");
        Ok(())
    }
    pub(crate) fn check_root(&self, p: &Project) -> Result<PathBuf, String> {
        let root = Path::new(&p.root);
        if !root.is_absolute()
            || !root.is_dir()
            || root.parent().is_none()
            || p.root.chars().any(char::is_control)
        {
            return Err("Choose an existing project folder as the document root.".into());
        }
        let real = fs::canonicalize(root).map_err(|e| e.to_string())?;
        let private = fs::canonicalize(&self.home).map_err(|e| e.to_string())?;
        if private.starts_with(&real)
            || (real.starts_with(&private) && !real.starts_with(private.join("sample/public")))
        {
            return Err("The document root must not expose LiteAMP's private files.".into());
        }
        Ok(real)
    }
    fn mysql_initialized(&self, id: &str) -> Result<bool, String> {
        self.home
            .join("projects")
            .join(id)
            .join("mysql/data")
            .try_exists()
            .map_err(|e| format!("Could not check project database. {e}"))
    }

    // Only probe the target of an open editor, never every site at startup.
    pub fn project_options(&self, id: &str, root: &str) -> Result<(Option<Project>, bool), String> {
        if !id.is_empty() {
            let target = self.cfg.project(id)?;
            return Ok((None, self.mysql_initialized(&target.id)?));
        }
        if let Some(site) = self.archived_project(root) {
            return Ok((Some(site.clone()), self.mysql_initialized(&site.id)?));
        }
        Ok((None, false))
    }

    pub fn save_project(&mut self, p: Project) -> Result<(), String> {
        self.save_project_with_stop(p, false)
    }

    pub fn save_project_with_stop(&mut self, mut p: Project, stop: bool) -> Result<(), String> {
        self.reconcile();
        self.require_shutdown_complete(Some(&p.id))?;
        let mut cfg = self.cfg.clone();
        p.name = p.name.trim().to_string();
        p.normalize_hosts();
        let real = self.check_root(&p)?;
        if cfg.projects.iter().any(|item| {
            item.id != p.id && fs::canonicalize(&item.root).ok().as_ref() == Some(&real)
        }) {
            return Err("This folder already belongs to a project.".into());
        }
        if let Some(runtime) = &p.php_runtime {
            if cfg
                .projects
                .iter()
                .chain(&cfg.archived)
                .find(|old| old.id == p.id)
                .and_then(|old| old.php_runtime.as_ref())
                != Some(runtime)
            {
                runtime.validate()?;
            }
        }
        let mut reload_php = None;
        if self.reattach_project(&mut cfg, &mut p, &real)? || p.id.is_empty() {
            if p.id.is_empty() {
                p.template = None;
                p.admin_user.clear();
                p.id = Uuid::new_v4().simple().to_string();
            }
            cfg.selected = p.id.clone();
            cfg.projects.push(p);
        } else {
            let previous = cfg
                .projects
                .iter_mut()
                .find(|item| item.id == p.id)
                .ok_or("Project not found.")?;
            p.template = previous.template;
            p.admin_user = previous.admin_user.clone();
            if p.mariadb != previous.mariadb && self.mysql_initialized(&p.id)? {
                return Err(format!("This project already has {} data. To switch engines, export SQL and import it into a new project.", previous.mysql_name()));
            }
            if previous.host != p.host && crate::domains::mapping(&previous.host)?.owned {
                return Err("Disconnect the old domain in Settings before changing it.".into());
            }
            if !stop
                && self.stacks.contains_key(&p.id)
                && (p.mysql_port != previous.mysql_port
                    || p.postgres_port != previous.postgres_port
                    || p.port != previous.port
                    || p.root != previous.root
                    || p.host != previous.host
                    || p.aliases != previous.aliases
                    || p.wildcard != previous.wildcard
                    || p.rewrite != previous.rewrite
                    || p.https != previous.https
                    || p.https_port != previous.https_port
                    || p.mail != previous.mail
                    || p.mail_port != previous.mail_port
                    || p.mysql != previous.mysql
                    || p.mariadb != previous.mariadb
                    || p.postgresql != previous.postgresql)
            {
                return Err(
                    "Stop this project's services before changing its configuration.".into(),
                );
            }
            if stop && self.stacks.contains_key(&p.id) {
                let id = p.id.clone();
                *previous = p;
                self.commit_stopping(cfg, &id)?;
                self.record_for(&id, "LiteAMP", "Project saved. Services stopped.");
                return Ok(());
            }
            if p.php_runtime != previous.php_runtime && self.targets(&p.id).web {
                reload_php = Some(p.id.clone());
            }
            *previous = p;
        }
        if let Some(id) = reload_php {
            return self.switch_php(&id, cfg);
        }
        self.commit_ports(cfg, None)?;
        self.record("LiteAMP", "Project list saved.");
        Ok(())
    }
    // Keep the site's database sessions and all other stacks alive. Only
    // persist the new pin after its Apache/PHP readiness probe succeeds.
    fn switch_php(&mut self, id: &str, next: Config) -> Result<(), String> {
        next.validate()?;
        let web = Targets {
            web: true,
            ..Default::default()
        };
        self.stop_targets(id, web)?;
        let previous = std::mem::replace(&mut self.cfg, next);
        let result = self
            .start_targets(id, web, None)
            .and_then(|_| self.cfg.persist(&self.home));
        if let Err(error) = result {
            let shutdown = self.stop_targets(id, web);
            self.cfg = previous;
            if let Err(reason) = shutdown.and_then(|_| self.start_targets(id, web, None)) {
                return Err(format!(
                    "{error} Could not restart the previous PHP build. {reason}"
                ));
            }
            return Err(format!(
                "{error} The site is running with its previous PHP build."
            ));
        }
        self.record_for(id, "PHP", "PHP version changed. Web server restarted.");
        Ok(())
    }

    pub fn remove(&mut self, id: String) -> Result<(), String> {
        self.remove_with_stop(id, false)
    }

    pub fn remove_with_stop(&mut self, id: String, stop: bool) -> Result<(), String> {
        self.reconcile();
        self.require_shutdown_complete(Some(&id))?;
        let mut cfg = self.cfg.clone();
        if cfg.projects.len() == 1 {
            return Err("Keep at least one project.".into());
        }
        let idx = cfg
            .projects
            .iter()
            .position(|p| p.id == id)
            .ok_or("Project not found.")?;
        if crate::domains::mapping(&cfg.projects[idx].host)?.owned {
            return Err(
                "Select the project and disconnect its domain in Settings before removing it."
                    .into(),
            );
        }
        if !stop && self.stacks.contains_key(&id) {
            return Err("Stop this project's services before removing it.".into());
        }
        cfg.archived.push(cfg.projects.remove(idx));
        if cfg.selected == id {
            cfg.selected = cfg.projects[0].id.clone();
        }
        self.commit_stopping(cfg, &id)?;
        self.inboxes.retain(|(key, _)| key != &id);
        self.record(
            "LiteAMP",
            "Project removed from the list. Files and data were kept.",
        );
        Ok(())
    }
    fn work(&self) -> PathBuf {
        self.home.join("projects").join(&self.cfg.selected)
    }
    pub fn service_log(&self, id: ServiceId) -> Result<PathBuf, String> {
        let (relative, hint) = match id {
            ServiceId::Apache | ServiceId::Php => (
                PathBuf::from("web/error.log"),
                "Start this project's web server to create its error log.",
            ),
            ServiceId::Mysql | ServiceId::Postgresql => (
                Path::new(id.folder()).join("data/slow.log"),
                "Enable slow query logging and start this database to create its log.",
            ),
        };
        let path = self.work().join(&relative);
        if !path.is_file() {
            return Err(hint.into());
        }
        let home = self.home.canonicalize().map_err(|e| e.to_string())?;
        let expected = home
            .join("projects")
            .join(&self.cfg.selected)
            .join(relative);
        if path.canonicalize().map_err(|e| e.to_string())? != expected {
            return Err("The log must belong to the current project.".into());
        }
        Ok(path)
    }
    pub fn credentials(&self, id: ServiceId) -> Result<Credentials, String> {
        let s = self.cfg.current().settings(&self.cfg.settings);
        let active = self.targets(&self.cfg.selected);
        let (engine, port) = match id {
            ServiceId::Mysql if active.mysql => (Engine::MySql, s.mysql_port),
            ServiceId::Postgresql if active.pg => (Engine::Postgres, s.postgres_port),
            _ => return Err("Start the database to view its connection details.".into()),
        };
        Ok(vault::access(
            &self.cfg.selected,
            engine,
            port,
            &self.work().join(id.folder()),
        )?
        .project)
    }
    pub fn url(&mut self) -> Result<String, String> {
        self.project_url(&self.cfg.selected.clone())
    }

    pub fn project_url(&mut self, id: &str) -> Result<String, String> {
        self.project_host_url(id, None)
    }

    pub fn project_host_url(
        &mut self,
        id: &str,
        alternate: Option<&str>,
    ) -> Result<String, String> {
        self.reconcile();
        let mut p = self.cfg.project(id)?.clone();
        if !self.targets(id).web {
            return Err("Start the web server first.".into());
        }
        if let Some(name) = alternate {
            if !p.accepts_alternate(name) {
                return Err("Choose an alias or a subdomain belonging to this project.".into());
            }
            p.host = name.to_owned();
        }
        if let Some(setup) = self.project_web_setup(&p) {
            return Err(setup);
        }
        Ok(p.address())
    }

    pub fn control(
        &mut self,
        action: Action,
        service: Option<ServiceId>,
        port: Option<u16>,
    ) -> Result<(), String> {
        self.control_project(&self.cfg.selected.clone(), action, service, port)
    }

    pub fn control_project(
        &mut self,
        id: &str,
        action: Action,
        service: Option<ServiceId>,
        port: Option<u16>,
    ) -> Result<(), String> {
        self.cfg.project(id)?;
        self.run_action(id, action, service, port)
            .inspect_err(|error| self.record_for(id, "LiteAMP", error.clone()))
    }

    fn run_action(
        &mut self,
        id: &str,
        action: Action,
        service: Option<ServiceId>,
        port: Option<u16>,
    ) -> Result<(), String> {
        self.reconcile();
        let p = self.cfg.project(id)?;
        let running = self.targets(id);
        let targets = match service {
            Some(ServiceId::Apache | ServiceId::Php) => Targets {
                web: true,
                ..Targets::default()
            },
            Some(ServiceId::Mysql) => Targets {
                mysql: true,
                ..Targets::default()
            },
            Some(ServiceId::Postgresql) => Targets {
                pg: true,
                ..Targets::default()
            },
            None if action == Action::Start => Targets {
                web: true,
                mysql: p.mysql,
                pg: p.postgresql,
            },
            None => running,
        };
        if port.is_some() && (!targets.web || action != Action::Start || running.web) {
            return Err("Stop the web server before changing its port.".into());
        }
        if action != Action::Start {
            self.stop_targets(id, targets)?
        }
        if action != Action::Stop && (targets.web || targets.mysql || targets.pg) {
            self.start_targets(id, targets, port)?;
            if id == self.cfg.selected {
                self.launch_error = None;
            }
        }
        Ok(())
    }

    fn start_targets(
        &mut self,
        id: &str,
        targets: Targets,
        port: Option<u16>,
    ) -> Result<(), String> {
        let active = self.targets(id);
        let need = Targets {
            web: targets.web && !active.web,
            mysql: targets.mysql && !active.mysql,
            pg: targets.pg && !active.pg,
        };
        if need.mysql || need.pg {
            self.require_shutdown_complete(Some(id))?;
        }
        let mut cfg = self.cfg.clone();
        let p = cfg
            .projects
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("Project not found.")?;
        if let Some(port) = port {
            p.port = port
        }
        p.mysql |= targets.mysql;
        p.postgresql |= targets.pg;
        cfg.validate()?;
        let p = cfg.project(id)?;
        let s = &p.settings(&cfg.settings);
        let work = self.home.join("projects").join(id);
        if need.web {
            self.check_root(p)?;
            if let Some(runtime) = &p.php_runtime {
                runtime.validate()?;
            }
            if !self.router.available(p.port, &p.host) {
                return Err(format!(
                    "HTTP port {} is busy or restricted. Free the port or choose another.",
                    p.port
                ));
            }
            if !Path::new(&s.httpd).is_file() || !Path::new(&s.php).is_file() {
                return Err("Set up Apache and PHP in Settings.".into());
            }
            if p.https && !self.router.available(p.https_port, &p.host) {
                return Err(format!("HTTPS port {} is busy or restricted. Edit the project and choose another port.",p.https_port));
            }
            if p.mail && !free(p.mail_port) {
                return Err(format!(
                    "SMTP port {} is busy. Edit the project and choose another mail port.",
                    p.mail_port
                ));
            }
        }
        for (id, requested, port) in [
            (ServiceId::Mysql, need.mysql, s.mysql_port),
            (ServiceId::Postgresql, need.pg, s.postgres_port),
        ] {
            let name = if id == ServiceId::Mysql {
                p.mysql_name()
            } else {
                id.name()
            };
            if requested && !Path::new(id.path(s)).is_file() {
                return Err(format!("Set up {name} in Settings."));
            }
            if requested {
                crate::db::wait_for_port(name, port)?;
            }
        }
        private_dir(&work)?;
        let certificate = if need.web && p.https {
            Some(crate::tls::issue(&self.home, p, &work.join("tls"))?)
        } else {
            None
        };
        let mail = if need.web && p.mail {
            let inbox = self.inbox_for(id).cloned().unwrap_or_default();
            let server = inbox.listen(p.mail_port)?;
            Some((inbox, server))
        } else {
            None
        };
        // All children stay local to this attempt until every check succeeds.
        // Keep each staged server even if its own or a sibling's checks fail.
        let start_db =
            |engine, folder: &str, path: &str, port: u16, slot: &mut Option<DbServer>| {
                let dir = work.join(folder);
                let secrets = vault::access(&p.id, engine, port, &dir)?;
                let account = &secrets.project;
                DbServer::stage(
                    DbConfig {
                        engine,
                        mariadb: engine == Engine::MySql && p.mariadb,
                        mysql_options: s.mysql_options,
                        postgres_options: s.postgres_options,
                        binary: Path::new(path),
                        work: &dir,
                        port,
                        user: &account.user,
                        database: &account.database,
                        password: &account.password,
                        admin_password: &secrets.admin,
                    },
                    slot,
                )
            };
        let plan = if need.web {
            cfg.extension_plan(&self.home, s)?
        } else {
            None
        };
        let (mut mysql, mut pg) = (None, None);
        let (web, mysql_result, pg_result) = std::thread::scope(|scope| {
            let mysql = need.mysql.then(|| {
                scope
                    .spawn(|| start_db(Engine::MySql, "mysql", &s.mysqld, s.mysql_port, &mut mysql))
            });
            let pg = need.pg.then(|| {
                scope.spawn(|| {
                    start_db(
                        Engine::Postgres,
                        "postgresql",
                        &s.postgres,
                        s.postgres_port,
                        &mut pg,
                    )
                })
            });
            let web = need
                .web
                .then(|| {
                    WebServer::start_managed(
                        &mut self.router,
                        plan.as_ref(),
                        WebConfig {
                            apache_options: s.apache_options,
                            php_options: s.php_options,
                            httpd: Path::new(&s.httpd),
                            php: Path::new(&s.php),
                            fpm: (!s.fpm.is_empty()).then(|| Path::new(&s.fpm)),
                            root: Path::new(&p.root),
                            work: &work.join("web"),
                            port: p.port,
                            project_id: &p.id,
                            host: p.hostname(),
                            aliases: &p.aliases,
                            wildcard: p.wildcard,
                            rewrite: p.rewrite,
                            tls: certificate.as_ref().map(|files| TlsConfig {
                                port: p.https_port,
                                cert: &files.cert,
                                key: &files.key,
                            }),
                            smtp_port: p.mail.then_some(p.mail_port),
                        },
                    )
                })
                .transpose();
            let join = |handle: std::thread::ScopedJoinHandle<'_, Result<(), String>>| {
                handle
                    .join()
                    .map_err(|_| "A database worker failed to start.".to_owned())?
            };
            (web, mysql.map(join).transpose(), pg.map(join).transpose())
        });
        let mysql_name = p.mysql_name();
        let checked = web
            .and_then(|web| {
                if let Some(server) = &web {
                    templates::check_runtime(p, &server.php_version)?;
                }
                mysql_result
                    .map_err(|e| format!("{mysql_name} failed to start for {}. {e}", p.name))?;
                pg_result.map_err(|e| format!("PostgreSQL failed to start for {}. {e}", p.name))?;
                Ok(web)
            })
            .and_then(|web| {
                if self.cfg.project(id)? != cfg.project(id)? {
                    self.commit(cfg)?
                }
                Ok(web)
            });
        let web = match checked {
            Ok(web) => web,
            Err(reason) => return Err(self.rollback_databases(id, mysql, pg, reason)),
        };
        if let Some(v) = web {
            self.stacks.entry(id.to_owned()).or_default().web = Some(v);
            if let Some((inbox, server)) = mail {
                let port = server.port();
                let stack = self.stacks.get_mut(id).unwrap();
                stack.latest_mail = inbox.latest_id();
                stack.smtp = Some(server);
                self.inboxes.retain(|(key, _)| key != id);
                self.inboxes.push_front((id.to_owned(), inbox));
                self.prune_inboxes();
                self.record_for(id, "Mail", format!("Capturing SMTP on 127.0.0.1:{port}."));
            }
            self.record_for(
                id,
                "Apache",
                format!("PHP ready for {}.", self.cfg.project(id)?.address()),
            );
        }
        if let Some(v) = mysql {
            self.stacks.entry(id.to_owned()).or_default().mysql = Some(v);
            self.record_for(id, mysql_name, "Authenticated database query passed.")
        }
        if let Some(v) = pg {
            self.stacks.entry(id.to_owned()).or_default().pg = Some(v);
            self.record_for(id, "PostgreSQL", "Authenticated database query passed.")
        }
        Ok(())
    }

    fn stop_targets(&mut self, id: &str, t: Targets) -> Result<(), String> {
        let Some(stack) = self.stacks.get_mut(id) else {
            return self.require_shutdown_complete(Some(id));
        };
        let mut messages = Vec::new();
        if t.web {
            if let Some(web) = stack.web.as_mut() {
                web.stop()?;
                stack.web = None;
                if stack.smtp.take().is_some() {
                    messages.push(("Mail", "Mail capture stopped."));
                }
                messages.push(("Apache", "Web server stopped."));
            }
        }
        let mut problems = Vec::new();
        for (active, source, item) in [
            (
                t.mysql,
                self.cfg.project(id).map_or("MySQL", Project::mysql_name),
                &mut stack.mysql,
            ),
            (t.pg, "PostgreSQL", &mut stack.pg),
        ] {
            if let (true, Some(server)) = (active, item.as_mut()) {
                match server.stop() {
                    Ok(()) => {
                        *item = None;
                        messages.push((source, "Database stopped."));
                    }
                    Err(e) => problems.push(format!("{source} — {e}")),
                }
            }
        }
        if !stack.active() {
            self.stacks.remove(id);
        }
        self.prune_inboxes();
        for (source, message) in messages {
            self.record_for(id, source, message);
        }
        if problems.is_empty() {
            self.require_shutdown_complete(Some(id))
        } else {
            Err(problems.join(" "))
        }
    }

    pub fn stop_all(&mut self) -> Result<(), String> {
        self.reconcile();
        self.require_shutdown_complete(None)?;
        let mut errors = Vec::new();
        for id in self.stacks.keys().cloned().collect::<Vec<_>>() {
            if let Err(error) = self.stop_targets(&id, self.targets(&id)) {
                self.record_for(&id, "LiteAMP", &error);
                errors.push(format!("{}: {error}", self.cfg.project(&id)?.name));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join(" "))
        }
    }

    /// Call only after verifying the update and acquiring the shutdown gate.
    /// If the OS refuses installation, bring back only services that were up.
    pub fn install_app_update(
        &mut self,
        install: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.reconcile();
        self.require_shutdown_complete(None)?;
        let running: Vec<_> = self
            .stacks
            .iter()
            .filter(|(_, s)| s.active())
            .map(|(id, s)| (id.clone(), s.targets()))
            .collect();
        if let Err(mut e) = self.stop_all().and_then(|()| install()) {
            for (id, targets) in running {
                if let Err(reason) = self.start_targets(&id, targets, None) {
                    e.push_str(&format!(" Could not restore a running project. {reason}"));
                }
            }
            return Err(e);
        }
        Ok(())
    }

    pub fn terminal(&self) -> Result<(), String> {
        if let Some(runtime) = &self.cfg.current().php_runtime {
            runtime.validate()?;
        }
        self.project_cli(&self.cfg.selected)?
            .terminal(self.targets(&self.cfg.selected).web)
    }
}
