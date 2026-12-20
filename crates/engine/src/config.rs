use crate::{
    database_options::{MysqlOptions, PostgresOptions},
    web_options::{ApacheOptions, PhpOptions},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    io::Write,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct PhpRuntime {
    pub php: String,
    #[serde(default)]
    pub fpm: String,
}

impl PhpRuntime {
    pub(crate) fn validate(&self) -> Result<(), String> {
        for (label, file) in [("PHP", &self.php), ("PHP-FPM", &self.fpm)] {
            if label == "PHP-FPM" && cfg!(windows) && file.is_empty() {
                continue;
            }
            let path = Path::new(file);
            if !path.is_absolute() || file.chars().any(char::is_control) || !path.is_file() {
                return Err(format!(
                    "Choose an installed {label} executable in Project settings."
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RewriteMode {
    #[default]
    Inherit,
    FrontController,
    FilesOnly,
    Htaccess,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Project {
    #[serde(
        default,
        rename = "phpRuntime",
        skip_serializing_if = "Option::is_none"
    )]
    pub php_runtime: Option<PhpRuntime>,
    #[serde(default, rename = "mysqlPort", skip_serializing_if = "Option::is_none")]
    pub mysql_port: Option<u16>,
    #[serde(
        default,
        rename = "postgresPort",
        skip_serializing_if = "Option::is_none"
    )]
    pub postgres_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<crate::TemplateId>,
    #[serde(
        default,
        rename = "adminUser",
        skip_serializing_if = "String::is_empty"
    )]
    pub admin_user: String,
    pub id: String,
    pub name: String,
    pub root: String,
    pub port: u16,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub wildcard: bool,
    #[serde(default)]
    pub rewrite: RewriteMode,
    #[serde(default)]
    pub https: bool,
    #[serde(default = "https_port", rename = "httpsPort")]
    pub https_port: u16,
    #[serde(default)]
    pub mail: bool,
    #[serde(default = "mail_port", rename = "mailPort")]
    pub mail_port: u16,
    pub mysql: bool,
    /// This project's MySQL-compatible slot runs MariaDB. Older workspaces use MySQL.
    #[serde(default)]
    pub mariadb: bool,
    pub postgresql: bool,
    pub pinned: bool,
}
fn https_port() -> u16 {
    8443
}
fn mail_port() -> u16 {
    1025
}

impl Project {
    pub(crate) fn mysql_name(&self) -> &'static str {
        if self.mariadb {
            "MariaDB"
        } else {
            "MySQL"
        }
    }

    pub(crate) fn normalize_hosts(&mut self) {
        self.host = self.host.trim().to_ascii_lowercase();
        for name in &mut self.aliases {
            *name = name.trim().to_ascii_lowercase();
        }
    }

    pub(crate) fn exact_hosts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.host.as_str())
            .filter(|name| !name.is_empty())
            .chain(self.aliases.iter().map(String::as_str))
    }

    fn covers_subdomain(&self, name: &str) -> bool {
        self.wildcard
            && name
                .split_once('.')
                .is_some_and(|(_, suffix)| suffix == self.host)
    }

    pub(crate) fn accepts_alternate(&self, name: &str) -> bool {
        valid_domain(name)
            && (self.aliases.iter().any(|alias| name == alias) || self.covers_subdomain(name))
    }

    pub(crate) fn validate_hosts(&self) -> Result<(), String> {
        crate::router::validate_hosts(self.hostname(), &self.aliases, self.wildcard)?;
        if !self.host.is_empty() && !valid_domain(&self.host) {
            return Err("Use a local domain such as shop.localhost or shop.test.".into());
        }
        Ok(())
    }

    /// Never write resolved paths back to the workspace default. Unpinned
    /// projects follow updates, while explicit pins keep their exact build.
    pub(crate) fn settings(&self, defaults: &Settings) -> Settings {
        let mut resolved = defaults.clone();
        if let Some(runtime) = &self.php_runtime {
            resolved.php.clone_from(&runtime.php);
            resolved.fpm.clone_from(&runtime.fpm);
        }
        if self.mariadb {
            resolved.mysqld.clone_from(&defaults.mariadbd);
        }
        resolved.mysql_port = self.mysql_port.unwrap_or(defaults.mysql_port);
        resolved.postgres_port = self.postgres_port.unwrap_or(defaults.postgres_port);
        resolved
    }

    pub fn hostname(&self) -> &str {
        if self.host.is_empty() {
            "127.0.0.1"
        } else {
            &self.host
        }
    }
    pub fn address(&self) -> String {
        let (scheme, port, default) = if self.https {
            ("https", self.https_port, 443)
        } else {
            ("http", self.port, 80)
        };
        let suffix = if port == default {
            String::new()
        } else {
            format!(":{port}")
        };
        format!("{scheme}://{}{suffix}/", self.hostname())
    }
}

// Hostnames are shared across ports, even for stopped sites. Index both
// directions so a wildcard can be registered before or after an exact name.
#[derive(Default)]
struct HostIndex<'a> {
    exact: HashMap<&'a str, &'a Project>,
    first_child: HashMap<&'a str, (&'a str, &'a Project)>,
}

impl<'a> HostIndex<'a> {
    fn reserve(&mut self, project: &'a Project) -> Result<(), String> {
        let conflict = |name: &str, owner: &Project| {
            format!(
                "{name} overlaps a domain used by {}. Choose a unique local domain.",
                owner.name
            )
        };
        if project.wildcard {
            if let Some((name, owner)) = self.first_child.get(project.host.as_str()) {
                return Err(conflict(name, owner));
            }
        }
        for name in project.exact_hosts() {
            if let Some(owner) = self.exact.insert(name, project) {
                return Err(conflict(name, owner));
            }
            // Only a primary host can own a wildcard, and only its immediate
            // children match. A top-level suffix can never be a project host.
            if let Some((_, parent)) = name.split_once('.') {
                if parent.contains('.') {
                    if let Some(owner) = self.exact.get(parent) {
                        if owner.wildcard && owner.host == parent {
                            return Err(conflict(name, owner));
                        }
                    }
                    self.first_child.entry(parent).or_insert((name, project));
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn valid_domain(host: &str) -> bool {
    host.len() <= 253
        && (host.ends_with(".localhost") || host.ends_with(".test"))
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub httpd: String,
    pub php: String,
    pub fpm: String,
    pub mysqld: String,
    #[serde(default)]
    pub mariadbd: String,
    pub postgres: String,
    pub mysql_port: u16,
    pub postgres_port: u16,
    #[serde(default)]
    pub apache_options: ApacheOptions,
    #[serde(default)]
    pub php_options: PhpOptions,
    #[serde(default)]
    pub mysql_options: MysqlOptions,
    #[serde(default)]
    pub postgres_options: PostgresOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            httpd: String::new(),
            php: String::new(),
            fpm: String::new(),
            mysqld: String::new(),
            mariadbd: String::new(),
            postgres: String::new(),
            mysql_port: 13306,
            postgres_port: 15432,
            apache_options: ApacheOptions::default(),
            php_options: PhpOptions::default(),
            mysql_options: MysqlOptions::default(),
            postgres_options: PostgresOptions::default(),
        }
    }
}

#[derive(Copy, Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct LaunchPreferences {
    pub start_services: bool,
    pub start_in_tray: bool,
    pub close_to_tray: bool,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Config {
    #[serde(
        default,
        rename = "discoveryRoot",
        skip_serializing_if = "String::is_empty"
    )]
    pub discovery_root: String,
    #[serde(
        default,
        rename = "phpExtensions",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    pub php_extensions: std::collections::BTreeMap<String, crate::extensions::Profile>,
    pub projects: Vec<Project>,
    pub selected: String,
    pub settings: Settings,
    #[serde(default)]
    pub launch: LaunchPreferences,
    #[serde(default)]
    pub archived: Vec<Project>,
}

// Scope the Windows listener list to one batch of suggestions or status checks.
// Each candidate still requires an actual bind. Service starts check afresh.
#[derive(Default)]
pub(crate) struct PortProbe {
    #[cfg(windows)]
    listeners: Option<Vec<u16>>,
}

impl PortProbe {
    pub(crate) fn free(&mut self, port: u16) -> bool {
        if !matches!(port, 80 | 443 | 1024..) {
            return false;
        }
        #[cfg(windows)]
        if self
            .listeners
            .get_or_insert_with(crate::web::loopback_listeners)
            .contains(&port)
        {
            return false;
        }
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
    }
}

pub(crate) fn free(port: u16) -> bool {
    PortProbe::default().free(port)
}

fn portable_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn suggested_root(path: &Path) -> String {
    if path.join("public/index.php").is_file() {
        portable_path(&path.join("public"))
    } else {
        portable_path(path)
    }
}

pub(crate) fn private_dir(path: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(|e| format!("Cannot create {}. {e}", path.display()))
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Missing parent folder.")?;
    let mut file = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(data)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    file.persist(path)
        .map_err(|e| format!("Could not save {}. {e}", path.display()))?;
    Ok(())
}

impl Config {
    pub fn load(home: &Path) -> Result<Self, String> {
        let file = home.join("projects.json");
        if file.try_exists().map_err(|e| e.to_string())? {
            let data = fs::read(&file).map_err(|e| e.to_string())?;
            let cfg: Self = serde_json::from_slice(&data)
                .map_err(|e| format!("Invalid project list at {}. {e}", file.display()))?;
            cfg.validate()?;
            return Ok(cfg);
        }
        let root = home.join("sample/public");
        private_dir(&root)?;
        let index = root.join("index.php");
        if !index.exists() {
            write_atomic(&index, include_bytes!("../sample/index.php"))?;
        }
        let selected = Uuid::new_v4().simple().to_string();
        let settings = Settings::detect(home);
        let mut ports = PortProbe::default();
        let port = (8080..=65535)
            .find(|&p| p != settings.mysql_port && p != settings.postgres_port && ports.free(p))
            .ok_or("No web port is available.")?;
        let project = Project {
            php_runtime: None,
            mysql_port: None,
            postgres_port: None,
            template: None,
            admin_user: String::new(),
            id: selected.clone(),
            name: "Welcome".into(),
            root: portable_path(&root),
            port,
            host: "welcome.localhost".into(),
            aliases: vec![],
            wildcard: false,
            rewrite: RewriteMode::default(),
            https: false,
            https_port: https_port(),
            mail: false,
            mail_port: mail_port(),
            mysql: false,
            mariadb: false,
            postgresql: false,
            pinned: true,
        };
        let cfg = Self {
            discovery_root: String::new(),
            php_extensions: Default::default(),
            selected,
            projects: vec![project],
            settings,
            launch: LaunchPreferences::default(),
            archived: vec![],
        };
        cfg.persist(home)?;
        Ok(cfg)
    }

    pub fn current(&self) -> &Project {
        self.project(&self.selected).expect("validated selection")
    }

    pub fn project(&self, id: &str) -> Result<&Project, String> {
        self.projects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Project not found.".to_owned())
    }

    pub fn persist(&self, home: &Path) -> Result<(), String> {
        self.validate()?;
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&home.join("projects.json"), &data)
    }

    pub fn validate(&self) -> Result<(), String> {
        let s = &self.settings;
        s.apache_options.validate()?;
        s.php_options.validate()?;
        s.mysql_options.validate()?;
        s.postgres_options.validate()?;
        if s.mysql_port < 1024 || s.postgres_port < 1024 || s.mysql_port == s.postgres_port {
            return Err("Choose distinct database ports from 1024 to 65535.".into());
        }
        if !self.projects.iter().any(|p| p.id == self.selected) {
            return Err("Keep at least one selected project.".into());
        }
        let mut ids = HashSet::with_capacity(self.projects.len() + self.archived.len());
        for p in self.projects.iter().chain(&self.archived) {
            if p.id.len() != 32
                || !p.id.bytes().all(|b| b.is_ascii_hexdigit())
                || !ids.insert(&p.id)
            {
                return Err("Invalid or duplicate project ID.".into());
            }
        }
        let mut names = HashSet::with_capacity(self.projects.len());
        let mut hosts = HostIndex::default();
        for p in &self.projects {
            if p.name.trim().is_empty()
                || p.name.chars().count() > 90
                || p.name.chars().any(char::is_control)
            {
                return Err("Enter a project name with 1–90 characters.".into());
            }
            if !names.insert(p.name.to_lowercase()) {
                return Err(format!("A project named {} already exists.", p.name));
            }
            p.validate_hosts()?;
            hosts.reserve(p)?;
            if p.port != 80 && p.port < 1024 {
                return Err("Use port 80 or a port above 1023 for HTTP.".into());
            }
            if p.https && p.https_port != 443 && p.https_port < 1024 {
                return Err("Use port 443 or a port above 1023 for HTTPS.".into());
            }
            if p.mail && p.mail_port < 1024 {
                return Err("Use a port above 1023 for the mail tester.".into());
            }
            // Preserve legacy projects that share ports. Cross-site conflicts
            // are checked at start, against services actually listening.
            let mysql = p.mysql_port.unwrap_or(s.mysql_port);
            let postgres = p.postgres_port.unwrap_or(s.postgres_port);
            if mysql < 1024 || postgres < 1024 || mysql == postgres {
                return Err(format!(
                    "Choose distinct database ports above 1023 for {}.",
                    p.name
                ));
            }
            let ports = [
                mysql,
                postgres,
                p.port,
                if p.https { p.https_port } else { 0 },
                if p.mail { p.mail_port } else { 0 },
            ];
            for (index, &port) in ports.iter().enumerate().skip(2) {
                if port != 0 && ports[..index].contains(&port) {
                    return Err(format!("Port {port} is used twice. Choose separate ports for this project's services."));
                }
            }
        }
        Ok(())
    }

    pub fn alternative(&self, ports: &mut PortProbe) -> Option<u16> {
        let p = self.current();
        let start = p.port;
        let next = if start == 80 {
            8080
        } else {
            start.saturating_add(1)
        };
        (next..=65535).chain(1024..next).find(|&port| {
            port != p.mysql_port.unwrap_or(self.settings.mysql_port)
                && port != p.postgres_port.unwrap_or(self.settings.postgres_port)
                && !(p.mail && port == p.mail_port)
                && !(p.https && port == p.https_port)
                && ports.free(port)
        })
    }
}

// Only managed packs and explicit overrides are used on Windows. On Unix,
// packages installed by the system's package manager can also be selected.
fn discover(home: &Path, variable: &str, group: &str, names: &[&str]) -> String {
    if let Some(path) = env::var_os(variable) {
        let p = PathBuf::from(path);
        if p.is_absolute() && p.is_file() {
            return portable_path(&p);
        }
    }
    #[allow(unused_mut)]
    let mut folders = vec![home.join("runtimes").join(group)];
    #[cfg(unix)]
    {
        if group == "postgresql" {
            folders.push("/usr/lib/postgresql".into());
            folders.push("/Library/PostgreSQL".into());
        }
        if group == "mysql" {
            folders.push("/usr/local/mysql".into())
        }
    }
    let mut paths = vec![];
    for parent in folders {
        let mut children = fs::read_dir(&parent)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect::<Vec<_>>();
        children.sort_by_cached_key(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse::<u32>().ok())
                .take(3)
                .collect::<Vec<_>>()
        });
        for p in std::iter::once(parent).chain(children.into_iter().rev()) {
            paths.extend([p.join("bin"), p.join("sbin"), p]);
        }
    }
    #[cfg(unix)]
    for prefix in ["/opt/homebrew", "/usr/local", "/usr"] {
        paths.push(Path::new(prefix).join("bin"));
        paths.push(Path::new(prefix).join("sbin"));
        for pkg in [
            "httpd",
            "php",
            "postgresql",
            "postgresql@19",
            "postgresql@18",
            "postgresql@17",
            "postgresql@16",
            "mysql",
            "mysql@8.4",
            "mariadb",
            "mariadb@11.8",
        ] {
            let opt = Path::new(prefix).join("opt").join(pkg);
            paths.extend([opt.join("bin"), opt.join("sbin")]);
        }
    }
    for dir in paths.into_iter().filter(|p| p.is_absolute()) {
        for name in names {
            let binary = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
            if binary.is_file() {
                // Many Unix MariaDB packages also install mysqld as a link to
                // mariadbd. Do not advertise that same binary as Oracle MySQL.
                #[cfg(unix)]
                if group == "mysql"
                    && fs::canonicalize(&binary).is_ok_and(|target| target.ends_with("mariadbd"))
                {
                    continue;
                }
                // A first launch or a missing settings file must never make
                // an archived project runtime the default for new sites.
                #[cfg(windows)]
                if group == "php" && crate::php_versions::windows_php_major(&dir) != Some(8) {
                    continue;
                }
                return portable_path(&binary);
            }
        }
    }
    String::new()
}

#[cfg(all(test, windows))]
#[test]
fn archived_php_does_not_become_the_workspace_default() {
    let home = tempfile::tempdir().unwrap();
    let discover_php = || {
        discover(
            home.path(),
            "LITEAMP_TEST_DEFAULT_DISCOVERY",
            "php",
            &["php"],
        )
    };
    for (version, major) in [("5.6.40", 5), ("7.4.33", 7), ("8.5.13", 8)] {
        let dir = home.path().join("runtimes/php").join(version);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("php.exe"), []).unwrap();
        fs::write(dir.join(format!("php{major}ts.dll")), []).unwrap();
        fs::write(dir.join(format!("php{major}apache2_4.dll")), []).unwrap();
        if major == 8 {
            assert_eq!(PathBuf::from(discover_php()), dir.join("php.exe"));
        } else {
            assert!(discover_php().is_empty());
        }
    }
}

impl Settings {
    fn detect(home: &Path) -> Self {
        Self {
            httpd: discover(home, "LITEAMP_HTTPD", "apache", &["httpd", "apache2"]),
            php: discover(home, "LITEAMP_PHP", "php", &["php"]),
            fpm: if cfg!(windows) {
                String::new()
            } else {
                discover(
                    home,
                    "LITEAMP_FPM",
                    "php",
                    &[
                        "php-fpm",
                        "php-fpm8.6",
                        "php-fpm8.5",
                        "php-fpm8.4",
                        "php-fpm8.3",
                        "php-fpm8.2",
                    ],
                )
            },
            mysqld: discover(home, "LITEAMP_MYSQLD", "mysql", &["mysqld"]),
            mariadbd: discover(home, "LITEAMP_MARIADBD", "mariadb", &["mariadbd"]),
            postgres: discover(home, "LITEAMP_POSTGRES", "postgresql", &["postgres"]),
            ..Self::default()
        }
    }

    pub fn validate_paths(&self) -> Result<(), String> {
        for (label, file) in [
            ("Apache", &self.httpd),
            ("PHP", &self.php),
            ("PHP-FPM", &self.fpm),
            ("MySQL", &self.mysqld),
            ("MariaDB", &self.mariadbd),
            ("PostgreSQL", &self.postgres),
        ] {
            let p = Path::new(file);
            if !file.is_empty()
                && (!p.is_absolute() || !p.is_file() || file.chars().any(char::is_control))
            {
                return Err(format!(
                    "Select an absolute path to the {label} executable, or clear the field."
                ));
            }
        }
        Ok(())
    }
}
