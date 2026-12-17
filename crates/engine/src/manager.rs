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
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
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
    pub missing: bool,
    pub port: Option<u16>,
    pub version: String,
    pub issue: Option<String>,
}
#[derive(Serialize)]
pub struct Snapshot {
    pub projects: Vec<Project>,
    pub selected: String,
    pub settings: Settings,
    pub launch: LaunchPreferences,
    #[serde(rename = "launchError")]
    pub launch_error: Option<String>,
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

pub struct Manager {
    pub(crate) home: PathBuf,
    pub(crate) cfg: Config,
    web: Option<WebServer>,
    smtp: Option<MailServer>,
    inboxes: VecDeque<(String, Inbox)>,
    latest_mail: Option<String>,
    mysql: Option<DbServer>,
    pg: Option<DbServer>,
    logs: HashMap<String, VecDeque<Log>>,
    launch_handled: bool,
    launch_error: Option<String>,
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
            web: None,
            smtp: None,
            inboxes: VecDeque::new(),
            latest_mail: None,
            mysql: None,
            pg: None,
            logs: HashMap::new(),
            launch_handled: false,
            launch_error: None,
            tray: false,
            _instance: lock,
        };
        m.record("LiteAMP", "Workspace opened.");
        Ok(m)
    }

    pub(crate) fn record(&mut self, source: &'static str, text: impl Into<String>) {
        let events = self.logs.entry(self.cfg.selected.clone()).or_default();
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
        self.web.is_some() || self.mysql.is_some() || self.pg.is_some() || self.smtp.is_some()
    }

    fn inbox(&self) -> Option<&Inbox> {
        self.inboxes
            .iter()
            .find(|(key, _)| key == &self.cfg.selected)
            .map(|(_, inbox)| inbox)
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

    pub fn reconcile(&mut self) -> bool {
        let mut changed = false;
        if self.web.as_mut().is_some_and(|s| !s.is_running()) {
            self.web = None;
            self.smtp = None;
            self.record(
                "Apache",
                "The web server exited unexpectedly. Check the runtime settings and error log.",
            );
            changed = true;
        }
        if self.smtp.as_ref().is_some_and(|s| !s.is_running()) {
            self.smtp = None;
            // Avoid handing PHP mail to an unrelated program that takes over the port.
            self.web = None;
            self.record(
                "Mail",
                "SMTP capture stopped unexpectedly. The web server was stopped too.",
            );
            changed = true;
        }
        if self.smtp.is_some() {
            let latest = self.inbox().and_then(Inbox::latest_id);
            if self.latest_mail != latest {
                self.latest_mail = latest;
                changed = true;
            }
        }
        for id in [ServiceId::Mysql, ServiceId::Postgresql] {
            let db = if id == ServiceId::Mysql {
                &mut self.mysql
            } else {
                &mut self.pg
            };
            if db.as_mut().is_some_and(|s| !s.is_running()) {
                *db = None;
                self.record(id.name(), "Database process exited unexpectedly.");
                changed = true;
            }
        }
        changed
    }

    pub fn snapshot(&mut self) -> Snapshot {
        self.reconcile();
        let s = &self.cfg.settings;
        let p = self.cfg.current();
        let conflict = self.web.is_none() && !free(p.port);
        let services = ServiceId::ALL
            .into_iter()
            .map(|id| {
                let (running, port) = match id {
                    ServiceId::Apache => (self.web.is_some(), Some(p.port)),
                    ServiceId::Php => (self.web.is_some(), None),
                    ServiceId::Mysql => (self.mysql.is_some(), Some(s.mysql_port)),
                    ServiceId::Postgresql => (self.pg.is_some(), Some(s.postgres_port)),
                };
                let path = id.path(s);
                let issue = if !Path::new(path).is_file() {
                    Some(format!(
                        "Set up {} in Settings before starting this service.",
                        id.name()
                    ))
                } else if id == ServiceId::Php && cfg!(unix) && !Path::new(&s.fpm).is_file() {
                    Some("Select the PHP-FPM executable in Settings.".into())
                } else if id == ServiceId::Apache && !Path::new(&p.root).is_dir() {
                    Some("The document root is missing. Edit the project to locate it.".into())
                } else if !running && port.is_some_and(|n| !free(n)) {
                    Some(format!(
                        "Port {} is busy. Choose another port.",
                        port.unwrap()
                    ))
                } else {
                    None
                };
                let missing = !Path::new(path).is_file()
                    || (id == ServiceId::Php && cfg!(unix) && !Path::new(&s.fpm).is_file());
                Service {
                    id,
                    version: known_version(path),
                    running,
                    port,
                    issue,
                    missing,
                }
            })
            .collect();
        Snapshot {
            projects: self.cfg.projects.clone(),
            selected: p.id.clone(),
            settings: s.clone(),
            launch: self.cfg.launch,
            launch_error: self.launch_error.clone(),
            web_setup: self.web_setup(),
            https_issue: if p.https && self.web.is_none() && !free(p.https_port) {
                Some(format!("HTTPS port {} is busy or restricted. Free the port or edit this project to choose another.",p.https_port))
            } else {
                None
            },
            mail_running: self.smtp.is_some(),
            mail_count: self.inbox().map(Inbox::len).unwrap_or(0),
            services,
            alternative: if conflict {
                self.cfg.alternative()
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
        if self.running() {
            Err("Stop the running services before making this change.".into())
        } else {
            Ok(())
        }
    }
    fn commit(&mut self, cfg: Config) -> Result<(), String> {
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
        self.run_action(Action::Start, None, None).map_err(|error| {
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
        self.commit(cfg)?;
        self.record("LiteAMP", "Runtime settings saved.");
        Ok(())
    }
    pub fn select(&mut self, id: String) -> Result<(), String> {
        self.require_stopped()?;
        let mut cfg = self.cfg.clone();
        cfg.selected = id;
        self.commit(cfg)?;
        self.record("LiteAMP", "Project selected.");
        Ok(())
    }
    fn check_root(&self, p: &Project) -> Result<PathBuf, String> {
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
    pub fn save_project(&mut self, mut p: Project) -> Result<(), String> {
        let mut cfg = self.cfg.clone();
        p.name = p.name.trim().to_string();
        p.host = p.host.trim().to_ascii_lowercase();
        let real = self.check_root(&p)?;
        if cfg.projects.iter().any(|item| {
            item.id != p.id && fs::canonicalize(&item.root).ok().as_ref() == Some(&real)
        }) {
            return Err("This folder already belongs to a project.".into());
        }
        if p.id.is_empty() {
            self.require_stopped()?;
            p.template = None;
            p.admin_user.clear();
            p.id = if let Some(i) = cfg
                .archived
                .iter()
                .position(|q| fs::canonicalize(&q.root).ok().as_ref() == Some(&real))
            {
                let previous = cfg.archived.remove(i);
                p.template = previous.template;
                p.admin_user = previous.admin_user;
                previous.id
            } else {
                Uuid::new_v4().simple().to_string()
            };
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
            if previous.host != p.host && crate::domains::mapping(&previous.host)?.owned {
                return Err("Disconnect the old domain in Settings before changing it.".into());
            }
            if p.id == cfg.selected
                && (p.port != previous.port
                    || p.root != previous.root
                    || p.host != previous.host
                    || p.https != previous.https
                    || p.https_port != previous.https_port
                    || p.mail != previous.mail
                    || p.mail_port != previous.mail_port
                    || p.mysql != previous.mysql
                    || p.postgresql != previous.postgresql)
            {
                self.require_stopped()?;
            }
            *previous = p;
        }
        self.commit(cfg)?;
        self.record("LiteAMP", "Project list saved.");
        Ok(())
    }
    pub fn remove(&mut self, id: String) -> Result<(), String> {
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
        cfg.archived.push(cfg.projects.remove(idx));
        if cfg.selected == id {
            self.require_stopped()?;
            cfg.selected = cfg.projects[0].id.clone();
        }
        self.commit(cfg)?;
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
        let s = &self.cfg.settings;
        let (engine, port) = match id {
            ServiceId::Mysql if self.mysql.is_some() => (Engine::MySql, s.mysql_port),
            ServiceId::Postgresql if self.pg.is_some() => (Engine::Postgres, s.postgres_port),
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
        self.reconcile();
        if self.web.is_none() {
            return Err("Start the web server first.".into());
        }
        if let Some(setup) = self.web_setup() {
            return Err(setup);
        }
        Ok(self.cfg.current().address())
    }

    pub fn control(
        &mut self,
        action: Action,
        service: Option<ServiceId>,
        port: Option<u16>,
    ) -> Result<(), String> {
        self.run_action(action, service, port)
            .inspect_err(|error| self.record("LiteAMP", error.clone()))
    }

    fn run_action(
        &mut self,
        action: Action,
        service: Option<ServiceId>,
        port: Option<u16>,
    ) -> Result<(), String> {
        self.reconcile();
        let p = self.cfg.current();
        let running = Targets {
            web: self.web.is_some(),
            mysql: self.mysql.is_some(),
            pg: self.pg.is_some(),
        };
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
            self.stop_targets(targets)?
        }
        if action != Action::Stop && (targets.web || targets.mysql || targets.pg) {
            self.start_targets(targets, port)?;
            self.launch_error = None;
        }
        Ok(())
    }

    fn start_targets(&mut self, targets: Targets, port: Option<u16>) -> Result<(), String> {
        let need = Targets {
            web: targets.web && self.web.is_none(),
            mysql: targets.mysql && self.mysql.is_none(),
            pg: targets.pg && self.pg.is_none(),
        };
        let mut cfg = self.cfg.clone();
        let p = cfg
            .projects
            .iter_mut()
            .find(|p| p.id == cfg.selected)
            .unwrap();
        if let Some(port) = port {
            p.port = port
        }
        p.mysql |= targets.mysql;
        p.postgresql |= targets.pg;
        cfg.validate()?;
        let p = cfg.current();
        let s = &cfg.settings;
        let work = self.work();
        if need.web {
            self.check_root(p)?;
            if !free(p.port) {
                return Err(format!(
                    "HTTP port {} is busy or restricted. Free the port or choose another.",
                    p.port
                ));
            }
            if !Path::new(&s.httpd).is_file() || !Path::new(&s.php).is_file() {
                return Err("Set up Apache and PHP in Settings.".into());
            }
            if p.https && !free(p.https_port) {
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
            if requested && !Path::new(id.path(s)).is_file() {
                return Err(format!("Set up {} in Settings.", id.name()));
            }
            if requested && !free(port) {
                return Err(format!(
                    "{} port {port} is busy. Change it in Settings.",
                    id.name()
                ));
            }
        }
        private_dir(&work)?;
        let certificate = if need.web && p.https {
            Some(crate::tls::issue(
                &self.home,
                p.hostname(),
                &work.join("tls"),
            )?)
        } else {
            None
        };
        let mail = if need.web && p.mail {
            let inbox = self.inbox().cloned().unwrap_or_default();
            let server = inbox.listen(p.mail_port)?;
            Some((inbox, server))
        } else {
            None
        };
        // All children stay local to this attempt until every check succeeds.
        // Dropping a staged handle shuts down only that newly started server.
        let start_db = |engine, folder: &str, path: &str, port: u16| {
            let dir = work.join(folder);
            let secrets = vault::access(&p.id, engine, port, &dir)?;
            let account = &secrets.project;
            DbServer::start(DbConfig {
                engine,
                mysql_options: s.mysql_options,
                postgres_options: s.postgres_options,
                binary: Path::new(path),
                work: &dir,
                port,
                user: &account.user,
                database: &account.database,
                password: &account.password,
                admin_password: &secrets.admin,
            })
        };
        let (web, mysql, pg) = std::thread::scope(|scope| {
            let mysql = need
                .mysql
                .then(|| scope.spawn(|| start_db(Engine::MySql, "mysql", &s.mysqld, s.mysql_port)));
            let pg = need.pg.then(|| {
                scope.spawn(|| {
                    start_db(Engine::Postgres, "postgresql", &s.postgres, s.postgres_port)
                })
            });
            let web = need
                .web
                .then(|| {
                    WebServer::start(WebConfig {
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
                        tls: certificate.as_ref().map(|files| TlsConfig {
                            port: p.https_port,
                            cert: &files.cert,
                            key: &files.key,
                        }),
                        smtp_port: p.mail.then_some(p.mail_port),
                    })
                })
                .transpose();
            let join = |handle: std::thread::ScopedJoinHandle<'_, Result<DbServer, String>>| {
                handle
                    .join()
                    .map_err(|_| "A database worker failed to start.".to_owned())?
            };
            (web, mysql.map(join).transpose(), pg.map(join).transpose())
        });
        let web = web?;
        let mysql = mysql.map_err(|e| format!("MySQL failed to start. {e}"))?;
        let pg = pg.map_err(|e| format!("PostgreSQL failed to start. {e}"))?;
        if self.cfg.current() != cfg.current() {
            self.commit(cfg)?
        }
        if let Some(v) = web {
            self.web = Some(v);
            if let Some((inbox, server)) = mail {
                self.latest_mail = inbox.latest_id();
                let port = server.port();
                self.inboxes.retain(|(id, _)| id != &self.cfg.selected);
                self.inboxes.push_front((self.cfg.selected.clone(), inbox));
                self.inboxes.truncate(4);
                self.smtp = Some(server);
                self.record("Mail", format!("Capturing SMTP on 127.0.0.1:{port}."));
            }
            self.record(
                "Apache",
                format!("PHP ready for {}.", self.cfg.current().address()),
            );
        }
        if let Some(v) = mysql {
            self.mysql = Some(v);
            self.record("MySQL", "Authenticated database query passed.")
        }
        if let Some(v) = pg {
            self.pg = Some(v);
            self.record("PostgreSQL", "Authenticated database query passed.")
        }
        Ok(())
    }

    fn stop_targets(&mut self, t: Targets) -> Result<(), String> {
        if t.web {
            if let Some(web) = self.web.as_mut() {
                web.stop()?;
                self.web = None;
                if self.smtp.take().is_some() {
                    self.record("Mail", "Mail capture stopped.")
                }
                self.record("Apache", "Web server stopped.");
            }
        }
        let mut problems = Vec::new();
        for (active, id) in [(t.mysql, ServiceId::Mysql), (t.pg, ServiceId::Postgresql)] {
            let item = if id == ServiceId::Mysql {
                &mut self.mysql
            } else {
                &mut self.pg
            };
            if let (true, Some(server)) = (active, item.as_mut()) {
                match server.stop() {
                    Ok(()) => {
                        *item = None;
                        self.record(id.name(), "Database stopped.");
                    }
                    Err(e) => problems.push(format!("{} — {e}", id.name())),
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join(" "))
        }
    }

    pub fn terminal(&self) -> Result<(), String> {
        let cfg = &self.cfg;
        let root = Path::new(&cfg.current().root);
        if !root.is_dir() {
            return Err("The project folder has moved.".into());
        }
        let s = &cfg.settings;
        let paths = [&s.php, &s.mysqld, &s.postgres]
            .into_iter()
            .filter(|f| Path::new(f).is_file())
            .filter_map(|p| Path::new(p).parent().map(Path::to_path_buf));
        let inherited = env::var_os("PATH").unwrap_or_default();
        let path = env::join_paths(paths.chain(env::split_paths(&inherited)))
            .map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let system = env::var_os("SystemRoot").ok_or("Cannot find the system directory.")?;
            let mut c = Command::new(PathBuf::from(system).join("System32/cmd.exe"));
            c.arg("/d").creation_flags(0x10);
            let web = self.work().join("web");
            if web.join("php.ini").is_file() {
                c.env("PHPRC", web);
            }
            c
        };
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut c = Command::new("/usr/bin/open");
            c.args(["-a", "Terminal"]).arg(root);
            c
        };
        #[cfg(target_os = "linux")]
        let mut cmd = {
            let mut c = Command::new("x-terminal-emulator");
            c.arg("--working-directory").arg(root);
            c
        };
        cmd.env("PATH", path)
            .current_dir(root)
            .spawn()
            .map_err(|e| format!("Could not open the terminal. {e}"))?;
        Ok(())
    }
}
