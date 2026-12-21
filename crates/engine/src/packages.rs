//! Resolve publisher metadata on explicit request. Keep the catalog out of the
//! workspace lock so a slow update check never delays Stop or Quit.
use crate::{manager::known_version, Manager, ServiceId};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};
use ServiceId::*;

#[derive(Clone, Copy, Serialize)]
pub struct DownloadProgress {
    pub id: ServiceId,
    pub phase: &'static str,
    pub received: u64,
    pub total: u64,
}
type Observer<'a> = &'a dyn Fn(DownloadProgress) -> bool;

#[derive(Clone, Debug)]
pub struct Release {
    pub id: ServiceId,
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Serialize)]
pub struct RuntimePackage {
    pub id: ServiceId,
    pub mariadb: bool,
    pub installed: Option<String>,
    pub version: String,
    pub size: u64,
    pub status: &'static str,
    pub note: String,
    #[serde(rename = "checkError")]
    pub check_error: Option<String>,
    #[serde(rename = "phpReleases", skip_serializing_if = "Vec::is_empty")]
    pub php_releases: Vec<PhpRelease>,
}

#[derive(Serialize)]
pub struct PhpRelease {
    pub version: String,
    pub size: u64,
    pub installed: bool,
}

#[derive(Clone)]
pub struct Catalog {
    entries: Vec<(Release, String)>,
    #[cfg(windows)]
    php_alternatives: Vec<Release>,
    #[cfg(unix)]
    system: Vec<UnixPackage>,
}

#[cfg(unix)]
#[derive(Clone)]
struct UnixPackage {
    id: ServiceId,
    installed: Option<String>,
    version: String,
    note: String,
    error: Option<String>,
}

impl Default for Catalog {
    fn default() -> Self {
        let entries=[
            (Apache,"2.4.72","https://www.apachelounge.com/download/VS18/binaries/httpd-2.4.72-261209-Win64-VS18.zip",14809387,"12940ba85884332b3cbf6c0e3b03dd74819087df6bc42032b4105b7d847c61a2"),
            (Php,"8.6.0","https://downloads.php.net/~windows/releases/archives/php-8.6.0-Win32-vs18-x64.zip",39726247,"daf3639addc12197bfea7aff8797edc78939f5d8809e0cced49d899347c337b0"),
            (Mysql,"26.10.0.1","https://cdn.mysql.com/Downloads/MySQL-26.10/mysql-26.10.0.1-winx64.zip",384547931,"8f313612e2efbb46643d7105595373daa77cb55179715cb6ac96382457c21291"),
            (Mysql,"11.8.10","https://archive.mariadb.org/mariadb-11.8.10/winx64-packages/mariadb-11.8.10-winx64.zip",99027722,"05d04b46763ea3dc9111bfc82dc061e0a158c682a73d31ba34b13f2653c88d17"),
            (Postgresql,"19.0","https://get.enterprisedb.com/postgresql/postgresql-19.0-4-windows-x64-binaries.zip",68540492,"f46b3a4e94a932a3627e0ebc88935a13ed61cee9f6c476b6860635a76eb37e80")
        ];
        Self {
            entries: entries
                .into_iter()
                .map(|(id, v, url, size, hash)| {
                    (
                        Release {
                            id,
                            version: v.into(),
                            url: url.into(),
                            size,
                            sha256: hash.into(),
                        },
                        String::new(),
                    )
                })
                .collect(),
            #[cfg(windows)]
            php_alternatives: [
                ("8.5.13", "vs17", 36539776, "792fe1553895ee98f9bc3c9d50c539910f7d0066676a6523207ca91429d4d475"),
                ("8.4.28", "vs17", 35555433, "59ccaa095d0f0c3fbb9f7e2bfd86713ebac032d5783cc22bc8934e2285629999"),
                ("8.3.37", "vs16", 34336253, "07984bdcfd4391888954c2e73b1cf2c0d403cfa5fd8cb32ad60ddcd854c6b7de"),
                ("8.2.36", "vs16", 33897652, "324a5d297a82e2d8f3748c8a30b61247cb70fa1fc54927f6ccb5d9272ee437f7"),
                // Final Windows TS x64 builds. These are opt-in pins outside the
                // live feed. SHA-256 checked against ScoopInstaller/Versions.
                // The archive server requires the original compiler tag case.
                ("7.4.33", "vc15", 26237519, "cdbb85b45f38f282f05764ca08648b5f92db99c75b2fb3848eb4a559f6553b48"),
                ("7.3.33", "VC15", 25760881, "eabf265d817ea534eeeeb51995693a8fd215bc6cfc42d5fcd5e5cd56a1d5da53"),
                ("7.2.34", "VC15", 26265301, "3a3d026aacf8da57ff01ace2f78f8f57494744bfb669f8545cc8f9c4ff0450a5"),
                ("7.1.33", "VC14", 24407222, "2f6b0c6b62de88cf5cc16e68ac6d5e3b73fc01bcb03b51fe8c8534965b8e808c"),
                ("7.0.33", "VC14", 24539294, "8a22c93732b576507888e011b147df80beee7b7e24f527cb6e1282b5228350c2"),
                ("5.6.40", "VC11", 23154551, "b312df0b16ec645adfd7ad39ce6f9dd294a4dfeb8130ee8041f8af0f89f62904"),
            ].into_iter().map(|(version, compiler, size, hash)| Release {
                id: Php,
                version: version.into(),
                url: format!("https://downloads.php.net/~windows/releases/archives/php-{version}-Win32-{compiler}-x64.zip"),
                size,
                sha256: hash.into(),
            }).collect(),
            #[cfg(unix)]
            system: ServiceId::ALL
                .into_iter()
                .map(|id| UnixPackage {
                    id,
                    installed: None,
                    version: String::new(),
                    note: crate::unix_updates::guidance(id),
                    error: None,
                })
                .collect(),
        }
    }
}

pub(crate) fn curl(url: &str, limit: u64, seconds: u16) -> Result<std::process::Command, String> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").ok_or("Missing Windows system folder.")?;
        let mut c = std::process::Command::new(Path::new(&root).join("System32/curl.exe"));
        c.creation_flags(0x08000000);
        c
    };
    #[cfg(unix)]
    let mut cmd = std::process::Command::new("/usr/bin/curl");
    cmd.args([
        "--disable",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--connect-timeout",
        "10",
        "--max-time",
        &seconds.to_string(),
        "--max-filesize",
        &limit.to_string(),
        "--url",
        url,
    ]);
    Ok(cmd)
}
fn response(cmd: &mut std::process::Command) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("Unable to run curl. {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Download failed. {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| "Invalid update metadata.".into())
}
pub(crate) fn fetch_text(url: &str) -> Result<String, String> {
    response(&mut curl(url, 4 * 1024 * 1024, 25)?)
}
pub(crate) fn download_size(url: &str) -> Result<u64, String> {
    response(curl(url, 1024 * 1024 * 1024, 25)?.arg("--head"))?
        .lines()
        .rev()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, size)| size.trim().parse().ok())
        .ok_or("Missing download size.".into())
}

const MANAGED: bool = cfg!(all(windows, target_arch = "x86_64"));
fn parts(version: &str) -> Option<Vec<u32>> {
    let v: Vec<_> = version
        .split('.')
        .map(|n| n.parse::<u32>().ok())
        .collect::<Option<_>>()?;
    (2..=4).contains(&v.len()).then_some(v)
}

impl Catalog {
    pub fn refresh(&mut self) {
        #[cfg(unix)]
        std::thread::scope(|s| {
            for item in &mut self.system {
                s.spawn(move || {
                    item.installed = crate::unix_updates::installed(item.id);
                    match crate::unix_updates::check(item.id) {
                        Ok((version, note)) => {
                            item.version = version;
                            item.note = note;
                            item.error = None;
                        }
                        Err(e) => item.error = Some(e),
                    }
                });
            }
        });
        #[cfg(windows)]
        if MANAGED {
            let php = std::thread::scope(|s| {
                for (current, notice) in self.entries.iter_mut().filter(|(r, _)| r.id != Php) {
                    s.spawn(move || {
                        let latest = if current.is_mariadb() {
                            crate::releases::mariadb()
                        } else {
                            crate::releases::latest(current.id)
                        };
                        *notice = match latest {
                            Ok(next) => current.accept(next).err().unwrap_or_default(),
                            Err(e) => format!("Could not refresh this listing. {e}"),
                        };
                    });
                }
                crate::releases::php_releases()
            });
            if let Some((current, notice)) = self.entries.iter_mut().find(|(r, _)| r.id == Php) {
                *notice = php
                    .and_then(|builds| refresh_php(current, &mut self.php_alternatives, builds))
                    .err()
                    .unwrap_or_default();
            }
        }
    }

    #[cfg(windows)]
    fn php_releases(&self) -> impl Iterator<Item = &Release> {
        self.entries
            .iter()
            .map(|(r, _)| r)
            .filter(|r| r.id == Php)
            .chain(self.php_alternatives.iter())
    }
}

#[cfg(windows)]
fn refresh_php(
    latest: &mut Release,
    alternatives: &mut Vec<Release>,
    builds: Vec<Result<Release, String>>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    let mut branches = vec![latest.clone()];
    branches.append(alternatives);
    for build in builds {
        let result = build.and_then(|next| {
            if next.id != Php || !next.version.starts_with("8.") {
                return Err("Archived PHP releases cannot be changed by the update feed.".into());
            }
            let branch = next.version.rsplit_once('.').map(|(v, _)| v);
            if let Some(current) = branches
                .iter_mut()
                .find(|r| r.version.rsplit_once('.').map(|(v, _)| v) == branch)
            {
                current.accept(next)
            } else if next.valid() {
                branches.push(next);
                Ok(())
            } else {
                Err("Invalid PHP release.".into())
            }
        });
        if let Err(e) = result {
            errors.push(e);
        }
    }
    branches.sort_by_cached_key(|r| std::cmp::Reverse(parts(&r.version)));
    *latest = branches.remove(0);
    *alternatives = branches;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" "))
    }
}

impl Release {
    // EDB revision numbers and Apache Lounge build dates can change even when
    // the upstream product version is unchanged.
    fn revision(&self, url: &str) -> Option<u32> {
        let filename = url.rsplit('/').next()?;
        let prefix = match self.id {
            Apache => "httpd",
            Postgresql => "postgresql",
            _ => return None,
        };
        filename
            .strip_prefix(&format!("{prefix}-{}-", self.version))?
            .split('-')
            .next()?
            .parse()
            .ok()
    }

    #[cfg(windows)]
    fn accept(&mut self, next: Release) -> Result<(), String> {
        if !next.valid()
            || next.id != self.id
            || next.is_mariadb() != self.is_mariadb()
            || parts(&next.version) < parts(&self.version)
        {
            return Err(
                "The release feed is behind or invalid. Keeping the previous listing.".into(),
            );
        }
        if self.version == next.version {
            if self.url == next.url {
                // Keep the bundled digest if Oracle also lists this signed build.
                if self.size != next.size || (!next.sha256.is_empty() && self.sha256 != next.sha256)
                {
                    return Err(
                        "The publisher changed this file. The verified build is still selected."
                            .into(),
                    );
                }
                return Ok(());
            }
            if self.revision(&next.url) <= self.revision(&self.url) {
                return Err(
                    "Could not confirm a newer build. Keeping the previous listing.".into(),
                );
            }
        }
        *self = next;
        Ok(())
    }

    fn progress(
        &self,
        notify: Observer<'_>,
        phase: &'static str,
        received: u64,
    ) -> Result<(), String> {
        if notify(DownloadProgress {
            id: self.id,
            phase,
            received,
            total: self.size,
        }) {
            Ok(())
        } else {
            Err("Installation cancelled. Your existing runtime is unchanged.".into())
        }
    }
    #[cfg(windows)]
    fn download(&self, path: &Path, notify: Observer<'_>) -> Result<(), String> {
        download_file(&self.url, self.size, path, |n| {
            self.progress(notify, "download", n)
        })
    }
}

pub(crate) fn download_file(
    url: &str,
    size: u64,
    path: &Path,
    progress: impl Fn(u64) -> Result<(), String>,
) -> Result<(), String> {
    download_with_command(&mut curl(url, size, 1800)?, path, progress)
}

pub(crate) fn download_with_command(
    cmd: &mut std::process::Command,
    path: &Path,
    mut progress: impl FnMut(u64) -> Result<(), String>,
) -> Result<(), String> {
    use std::{process::Stdio, time::Duration};
    progress(0)?;
    let mut child = cmd
        .arg("--output")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(err)?;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let out = child.wait_with_output().map_err(err)?;
                if out.status.success() {
                    return Ok(());
                }
                return Err(format!(
                    "Download failed. {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            Ok(None) => {
                let received = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                if let Err(e) = progress(received) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err(e));
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
impl Release {
    // Runtime folders are distinct, while the project service, credentials,
    // and data slot are shared. Only publisher URLs enter the catalog.
    fn is_mariadb(&self) -> bool {
        self.id == Mysql && self.url.starts_with("https://archive.mariadb.org/mariadb-")
    }

    fn runtime_folder(&self) -> &'static str {
        if self.is_mariadb() {
            "mariadb"
        } else {
            self.id.folder()
        }
    }

    fn valid(&self) -> bool {
        let source = match self.id {
            Apache => "https://www.apachelounge.com/download/",
            Php => "https://downloads.php.net/~windows/releases/",
            Mysql if self.is_mariadb() => "https://archive.mariadb.org/mariadb-",
            Mysql => "https://cdn.mysql.com/Downloads/MySQL-",
            Postgresql => "https://get.enterprisedb.com/postgresql/",
        };
        self.url.starts_with(source)
            && self.url.ends_with(".zip")
            && !self.url.contains("..")
            && (1..=1024 * 1024 * 1024).contains(&self.size)
            && self.version.len() < 32
            && self
                .version
                .bytes()
                .all(|c| c.is_ascii_digit() || c == b'.')
            && parts(&self.version).is_some()
            && ((self.id == Mysql && !self.is_mariadb() && self.sha256.is_empty())
                || (self.sha256.len() == 64 && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())))
    }
    fn required(&self) -> &'static [&'static str] {
        match self.id {
            Apache => &[
                "bin/httpd.exe",
                "modules/mod_rewrite.so",
                "bin/libhttpd.dll",
            ],
            Php if self.version.starts_with("5.") => &[
                "php.exe",
                "php5apache2_4.dll",
                "php5ts.dll",
                "ext/php_pdo_mysql.dll",
                "ext/php_pdo_pgsql.dll",
            ],
            Php if self.version.starts_with("7.") => &[
                "php.exe",
                "php7apache2_4.dll",
                "php7ts.dll",
                "ext/php_pdo_mysql.dll",
                "ext/php_pdo_pgsql.dll",
            ],
            Php => &[
                "php.exe",
                "php8apache2_4.dll",
                "php8ts.dll",
                "ext/php_pdo_mysql.dll",
                "ext/php_pdo_pgsql.dll",
            ],
            Mysql if self.is_mariadb() => &[
                "bin/mariadbd.exe",
                "bin/server.dll",
                "bin/mariadb-install-db.exe",
                "bin/mariadb.exe",
                "bin/mariadb-dump.exe",
            ],
            Mysql => &["bin/mysqld.exe", "bin/mysql.exe", "bin/mysqladmin.exe"],
            Postgresql => &[
                "bin/postgres.exe",
                "bin/psql.exe",
                "bin/pg_ctl.exe",
                "bin/initdb.exe",
            ],
        }
    }
    fn target(&self, home: &Path) -> PathBuf {
        let dir = home.join("runtimes").join(self.runtime_folder());
        let target = dir.join(&self.version);
        if let Some(build) = self.revision(&self.url) {
            if fs::read_to_string(target.join(".source")).is_ok_and(|url| url != self.url) {
                return dir.join(format!("{}-build{build}", self.version));
            }
        }
        target
    }

    fn migration(&self, manager: &Manager) -> Option<String> {
        let version = match self.id {
            Postgresql => format!("postgres-{}", self.version.split('.').next()?),
            Mysql => format!(
                "{}-{}",
                self.runtime_folder(),
                self.version
                    .split('.')
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(".")
            ),
            _ => return None,
        };
        for p in manager.cfg.projects.iter().chain(&manager.cfg.archived) {
            if self.id == Mysql && self.is_mariadb() != p.mariadb {
                continue;
            }
            let data = manager
                .home
                .join("projects")
                .join(&p.id)
                .join(self.id.folder())
                .join("data");
            if !matches!(data.try_exists(), Ok(false))
                && !fs::read_to_string(data.join(".liteamp-runtime"))
                    .is_ok_and(|marker| crate::db::compatible_runtime(&marker, &version))
            {
                return Some(format!("{} has data from another or unknown release. Back it up and migrate before switching versions.",p.name));
            }
        }
        None
    }
    fn info(&self, manager: &Manager, notice: &str) -> RuntimePackage {
        let binary = if self.is_mariadb() {
            &manager.cfg.settings.mariadbd
        } else {
            self.id.path(&manager.cfg.settings)
        };
        let path = Path::new(binary);
        let installed = path.is_file().then(|| known_version(binary));
        let mut result = RuntimePackage {
            id: self.id,
            mariadb: self.is_mariadb(),
            status: "available",
            size: self.size,
            version: self.version.clone(),
            note: String::new(),
            installed,
            check_error: (!notice.is_empty()).then(|| notice.to_string()),
            php_releases: Vec::new(),
        };
        if !MANAGED {
            result.size = 0;
            result.version.clear();
            result.status = "manual";
            result.note =
                "Use a native build for this CPU and set the executable path below.".into();
            return result;
        }
        let active = result.installed.as_deref().and_then(parts);
        let managed = path.starts_with(manager.home.join("runtimes").join(self.runtime_folder()));
        if result.installed.is_some() && !managed {
            result.installed = Some("Custom path".into());
            result.note =
                "Installing will switch this path to a managed copy and keep your original files."
                    .into();
        } else if active.is_some() && active >= parts(&self.version) {
            result.status = "installed";
            if active > parts(&self.version) {
                result.version.clear();
                result.note = "The installed version is newer than this listing.".into();
            } else if let Some(new) = self.revision(&self.url) {
                let previous = path
                    .ancestors()
                    .nth(2)
                    .and_then(|dir| fs::read_to_string(dir.join(".source")).ok())
                    .and_then(|url| self.revision(&url));
                if previous.is_some_and(|old| old < new) {
                    result.status = "update";
                    result.version = format!("{} (build {new})", self.version);
                }
            }
        } else if result.installed.is_some() {
            result.status = "update";
        }
        if result.status != "installed" {
            if let Some(note) = self.migration(manager) {
                result.status = "migration";
                result.note = note;
            } else if result.status == "update" && matches!(self.id, Mysql | Postgresql) {
                result.note = "Back up your databases before updating.".into();
            }
        }
        result
    }
}

impl Manager {
    pub fn runtime_packages(&self, catalog: &Catalog) -> Vec<RuntimePackage> {
        #[cfg(unix)]
        return catalog.system.iter().map(|item| {
            // The package manager can report a different installation than
            // the executable selected in Settings. Never run it for a label.
            let path = item.id.path(&self.cfg.settings);
            let installed = Path::new(path).is_file().then(|| {
                let label = if item.id == Php {
                    crate::php_versions::php_version(path)
                } else {
                    known_version(path)
                };
                if label == "—" { "Configured path".to_owned() } else { label }
            });
            let mut note = item.note.clone();
            if let Some(system) = &item.installed {
                if Some(system) != installed.as_ref() {
                    note = format!("System package {system}. {note}");
                }
            }
            if matches!(item.id, Mysql | Postgresql) {
                note.push_str(" Back up existing databases and check migration requirements before upgrading.");
            }
            RuntimePackage {
                id: item.id,
                mariadb: false,
                installed,
                version: item.version.clone(),
                size: 0,
                status: "manual",
                note,
                check_error: item.error.clone(),
                php_releases: Vec::new(),
            }
        }).chain(catalog.entries.iter().filter(|(r, _)| r.is_mariadb()).map(|(r, _)| {
            let mut package = r.info(self, "");
            package.note = "Choose a native MariaDB 10.6+ installation with server and client tools. Select mariadbd under Executable paths.".into();
            package
        })).collect();
        #[cfg(windows)]
        catalog
            .entries
            .iter()
            .map(|(r, note)| {
                let mut package = r.info(self, note);
                if MANAGED && r.id == Php {
                    package.php_releases = catalog
                        .php_releases()
                        .map(|build| {
                            let target = build.target(&self.home);
                            PhpRelease {
                                version: build.version.clone(),
                                size: build.size,
                                installed: build.validate_files(&target).is_ok()
                                    && fs::read_to_string(target.join(".source"))
                                        .is_ok_and(|url| url == build.url),
                            }
                        })
                        .collect();
                }
                package
            })
            .collect()
    }
    pub fn install_package(&mut self, catalog: &Catalog, id: ServiceId) -> Result<(), String> {
        self.install_with_progress(catalog, id, &|_| true)
    }
    pub fn install_with_progress(
        &mut self,
        catalog: &Catalog,
        id: ServiceId,
        notify: Observer<'_>,
    ) -> Result<(), String> {
        self.install_version_with_progress(catalog, id, None, notify)
    }

    /// Explicit versions are installed alongside the default. Resolve only
    /// through the approved catalog, never a path or URL from the webview.
    pub fn install_version_with_progress(
        &mut self,
        catalog: &Catalog,
        id: ServiceId,
        version: Option<&str>,
        notify: Observer<'_>,
    ) -> Result<(), String> {
        let mariadb = id == Mysql && version == Some("mariadb");
        if let Some(version) = version.filter(|_| !mariadb) {
            #[cfg(windows)]
            if id == Php {
                let release = catalog
                    .php_releases()
                    .find(|r| r.version == version)
                    .ok_or("This PHP version is unavailable. Check for updates and try again.")?;
                self.provision(release, None, notify)?;
                self.record("PHP", format!("Installed PHP {version} for project use."));
                return Ok(());
            }
            return Err(format!(
                "Cannot install {} {version} alongside the default on this platform.",
                id.name()
            ));
        }
        // Only changing a workspace default requires downtime. Explicit
        // side-by-side installs above never overwrite an existing build.
        self.require_stopped()?;
        let release = catalog
            .entries
            .iter()
            .find(|(r, _)| r.id == id && r.is_mariadb() == mariadb)
            .ok_or("Unknown runtime.")?;
        self.install(&release.0, None, notify)
    }
    /// Offline provisioning accepts only the exact archives pinned at build time.
    pub fn install_pinned_archive(&mut self, id: ServiceId, file: &Path) -> Result<(), String> {
        self.require_stopped()?;
        let releases = Catalog::default();
        let (pin, _) = releases
            .entries
            .iter()
            .find(|(r, _)| r.id == id && !r.is_mariadb())
            .ok_or("Unknown runtime.")?;
        self.install(pin, Some(file), &|_| true)
    }

    fn install(
        &mut self,
        r: &Release,
        offline: Option<&Path>,
        notify: Observer<'_>,
    ) -> Result<(), String> {
        if !MANAGED || !r.valid() {
            return Err("This package is unavailable for this platform.".into());
        }
        if r.id == Php && !r.version.starts_with("8.") {
            return Err("Install archived PHP versions for individual projects only.".into());
        }
        let package = r.info(self, "");
        if package.status == "installed" {
            return Ok(());
        }
        if package.status == "migration" {
            return Err(package.note);
        }
        let target = self.provision(r, offline, notify)?;
        let mut cfg = self.cfg.clone();
        let binary = target.join(r.required()[0]).to_string_lossy().into_owned();
        if r.is_mariadb() {
            cfg.settings.mariadbd = binary;
        } else {
            r.id.set_path(&mut cfg.settings, binary);
        }
        cfg.persist(&self.home)?;
        self.cfg = cfg;
        self.record(
            if r.is_mariadb() {
                "MariaDB"
            } else {
                r.id.name()
            },
            format!("Installed {} in the LiteAMP runtime folder.", r.version),
        );
        Ok(())
    }

    fn provision(
        &self,
        r: &Release,
        offline: Option<&Path>,
        notify: Observer<'_>,
    ) -> Result<PathBuf, String> {
        if !MANAGED || !r.valid() {
            return Err("This package is unavailable for this platform.".into());
        }
        let target = r.target(&self.home);
        let parent = target.parent().unwrap();
        crate::config::private_dir(parent)?;
        if !target.exists() {
            let stage = tempfile::Builder::new()
                .prefix(".stage-")
                .tempdir_in(parent)
                .map_err(err)?;
            if let Some(archive) = offline {
                r.verify_and_extract(archive, stage.path(), notify)?;
            } else {
                #[cfg(windows)]
                {
                    let archive = tempfile::NamedTempFile::new_in(parent)
                        .map_err(err)?
                        .into_temp_path();
                    r.download(&archive, notify)?;
                    r.verify_and_extract(&archive, stage.path(), notify)?;
                }
            }
            r.validate_files(stage.path())?;
            fs::write(stage.path().join(".source"), &r.url).map_err(err)?;
            fs::rename(stage.path(), &target).map_err(err)?;
        }
        r.validate_files(&target)?;
        if fs::read_to_string(target.join(".source")).ok().as_ref() != Some(&r.url) {
            return Err(
                "An unrelated build occupies this version folder. Check the existing files.".into(),
            );
        }
        Ok(target)
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Release {
    fn validate_files(&self, base: &Path) -> Result<(), String> {
        for f in self.required() {
            if !base.join(f).is_file() {
                return Err(format!(
                    "Incomplete {} package. Missing {f}.",
                    if self.is_mariadb() {
                        "MariaDB"
                    } else {
                        self.id.name()
                    }
                ));
            }
        }
        Ok(())
    }

    fn verify_and_extract(
        &self,
        archive: &Path,
        stage: &Path,
        notify: Observer<'_>,
    ) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        self.progress(notify, "verify", self.size)?;
        let mut file = fs::File::open(archive).map_err(err)?;
        if file.metadata().map_err(err)?.len() != self.size {
            return Err("The download is incomplete.".into());
        }
        if self.sha256.is_empty() {
            #[cfg(windows)]
            crate::mysql_verify::verify(
                archive,
                fetch_text(&format!("{}.asc", self.url))?.as_bytes(),
            )?;
            #[cfg(not(windows))]
            return Err("Signature verification unavailable.".into());
        } else {
            let mut hasher = Sha256::new();
            std::io::copy(&mut file, &mut hasher).map_err(err)?;
            if format!("{:x}", hasher.finalize()) != self.sha256 {
                return Err("The SHA-256 checksum does not match. Nothing was installed.".into());
            }
        }
        let mut zip = zip::ZipArchive::new(file).map_err(err)?;
        let mut budget = 3 * 1024 * 1024 * 1024u64;
        let folder = match self.id {
            Apache => "Apache24".into(),
            Php => String::new(),
            Postgresql => "pgsql".into(),
            Mysql => format!("{}-{}-winx64", self.runtime_folder(), self.version),
        };
        if zip.len() > 25000 {
            return Err("Too many files in the download.".into());
        }
        for i in 0..zip.len() {
            if i % 64 == 0 {
                self.progress(notify, "extract", self.size)?;
            }
            let mut entry = zip.by_index(i).map_err(err)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.enclosed_name().ok_or("Unsafe archive path.")?;
            if entry.is_symlink()
                || entry.name().contains([':', '\\'])
                || name
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err("Unsupported archive entry.".into());
            }
            let Ok(path) = name.strip_prefix(&folder) else {
                continue;
            };
            let lower = path.to_string_lossy().to_ascii_lowercase();
            if self.id == Mysql
                && (path.starts_with("lib/plugin/debug") || path.starts_with("lib/mecab"))
            {
                continue;
            }
            if ["include", "doc", "StackBuilder", "pgAdmin 4", "dev"]
                .iter()
                .any(|d| path.starts_with(d))
                || [".pdb", ".lib", ".exp", "-debug.dll"]
                    .iter()
                    .any(|s| lower.ends_with(s))
            {
                continue;
            }
            budget = budget
                .checked_sub(entry.size())
                .ok_or("The package exceeds the extraction limit.")?;
            let out = stage.join(path);
            fs::create_dir_all(out.parent().unwrap()).map_err(err)?;
            let mut dest = fs::File::create_new(out).map_err(err)?;
            if std::io::copy(&mut entry, &mut dest).map_err(err)? != entry.size() {
                return Err("Truncated runtime file.".into());
            }
        }
        self.progress(notify, "extract", self.size)
    }
}

#[cfg(test)]
#[test]
fn local_runtime_inventory_follows_saved_paths_without_refreshing_the_catalog() {
    let temp = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(temp.path().to_owned()).unwrap();
    let catalog = Catalog::default();
    let php = |workspace: &Manager| {
        workspace
            .runtime_packages(&catalog)
            .into_iter()
            .find(|r| r.id == Php)
            .unwrap()
    };
    manager.cfg.settings.php.clear();
    assert_eq!(php(&manager).installed, None);
    let custom = temp.path().join("php8.4");
    fs::write(&custom, []).unwrap();
    manager.cfg.settings.php = custom.to_string_lossy().into_owned();
    let custom_pkg = php(&manager);
    assert!(custom_pkg.installed.is_some());
    #[cfg(unix)]
    assert_eq!(custom_pkg.installed.as_deref(), Some("8.4"));
    if MANAGED {
        assert_eq!(custom_pkg.installed.as_deref(), Some("Custom path"));
        assert!(custom_pkg.note.contains("managed copy"));
    }
    manager.cfg.settings.php.clear();
    assert_eq!(php(&manager).installed, None);
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::Write;

    fn previous() -> (tempfile::TempDir, Manager, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let mut manager = Manager::open(tmp.path().to_owned()).unwrap();
        let old = tmp.path().join("runtimes/apache/2.4.59/bin/httpd.exe");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, b"original server").unwrap();
        manager.cfg.settings.httpd = old.to_string_lossy().into_owned();
        manager.cfg.persist(&manager.home).unwrap();
        (tmp, manager, old)
    }

    fn fixture(tmp: &Path, filenames: &[&str]) -> (Release, PathBuf) {
        let mut r = Catalog::default().entries.remove(0).0;
        let path = tmp.join("fixture.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for name in filenames {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"mock server").unwrap();
        }
        drop(zip.finish().unwrap());
        let bytes = fs::read(&path).unwrap();
        r.size = bytes.len() as u64;
        r.sha256 = format!("{:x}", Sha256::digest(&bytes));
        (r, path)
    }
    const ARCHIVE: &[&str] = &[
        "Apache24/bin/httpd.exe",
        "Apache24/modules/mod_rewrite.so",
        "Apache24/bin/libhttpd.dll",
    ];

    #[test]
    fn php_alternatives_preserve_the_default_and_reject_unlisted_versions() {
        let (tmp, mut manager, _) = previous();
        let mut list = Catalog::default();
        let original = list.php_releases().next().unwrap().clone();
        let (fixture, path) = fixture(tmp.path(), original.required());
        // Use a test archive, with every required filename, for two versions.
        let mut primary = original;
        primary.sha256 = fixture.sha256.clone();
        primary.size = fixture.size;
        manager.install(&primary, Some(&path), &|_| true).unwrap();
        let previous_settings = manager.cfg.settings.clone();
        let before = fs::read(tmp.path().join("projects.json")).unwrap();
        let other = &mut list.php_alternatives[0];
        other.sha256 = fixture.sha256;
        other.size = fixture.size;
        let version = other.version.clone();
        manager.provision(other, Some(&path), &|_| true).unwrap();
        manager
            .install_version_with_progress(&list, Php, Some(&version), &|_| true)
            .unwrap();
        assert!(manager
            .install_version_with_progress(&list, Php, Some("../other"), &|_| true)
            .is_err());
        assert!(manager
            .install_version_with_progress(&list, Apache, Some(&version), &|_| true)
            .is_err());
        assert_eq!(manager.cfg.settings, previous_settings);
        assert_eq!(fs::read(tmp.path().join("projects.json")).unwrap(), before);
        let versions = manager.php_versions();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].version, primary.version);
        assert_eq!(versions[1].version, version);
        let packages = manager.runtime_packages(&list);
        assert_eq!(packages.len(), 5);
        let php = packages.iter().find(|pkg| pkg.id == Php).unwrap();
        assert_eq!(php.php_releases.iter().filter(|r| r.installed).count(), 2);
    }

    #[test]
    fn archived_php_is_pinned_and_only_installs_alongside_the_default() {
        let (tmp, mut manager, _) = previous();
        let before = fs::read(tmp.path().join("projects.json")).unwrap();
        let mut catalog = Catalog::default();
        let mut latest = catalog.php_releases().next().unwrap().clone();
        let archived = ["7.4.33", "7.3.33", "7.2.34", "7.1.33", "7.0.33", "5.6.40"];
        let mut unexpected = catalog.php_alternatives.last().unwrap().clone();
        unexpected.version = "5.6.99".into();
        assert!(refresh_php(
            &mut latest,
            &mut catalog.php_alternatives,
            vec![Ok(unexpected)],
        )
        .is_err());
        assert!(latest.version.starts_with("8."));
        let choices = manager.runtime_packages(&catalog);
        let php = choices.iter().find(|r| r.id == Php).unwrap();
        assert_eq!(php.version, latest.version);
        assert_eq!(
            php.php_releases
                .iter()
                .filter(|build| !build.version.starts_with("8."))
                .map(|build| build.version.as_str())
                .collect::<Vec<_>>(),
            archived
        );
        for version in archived {
            let release = catalog
                .php_alternatives
                .iter_mut()
                .find(|r| r.version == version)
                .unwrap();
            assert!(release.valid());
            assert!(release.url.starts_with(&format!(
                "https://downloads.php.net/~windows/releases/archives/php-{version}-Win32-"
            )));
            assert!(release.url.ends_with("-x64.zip"));
            let (test, zip) = fixture(tmp.path(), release.required());
            release.size = test.size;
            release.sha256 = test.sha256;
            assert!(manager.install(release, Some(&zip), &|_| true).is_err());
            let dir = manager.provision(release, Some(&zip), &|_| true).unwrap();
            assert!(dir
                .join(format!("php{}apache2_4.dll", &version[..1]))
                .is_file());
            assert!(latest.validate_files(&dir).is_err());
            manager
                .install_version_with_progress(&catalog, Php, Some(version), &|_| true)
                .unwrap();
        }
        assert_eq!(fs::read(tmp.path().join("projects.json")).unwrap(), before);
        let packages = manager.runtime_packages(&catalog);
        let php = packages.iter().find(|r| r.id == Php).unwrap();
        assert_eq!(
            php.php_releases.iter().filter(|r| r.installed).count(),
            archived.len()
        );
    }

    #[test]
    #[ignore = "downloads all six official archived Windows x64 PHP builds"]
    fn live_archived_php_builds() {
        let (_tmp, mut manager, _) = previous();
        let catalog = Catalog::default();
        let default = manager.cfg.settings.php.clone();
        for r in catalog
            .php_releases()
            .filter(|r| !r.version.starts_with("8."))
        {
            manager
                .install_version_with_progress(&catalog, Php, Some(&r.version), &|_| true)
                .unwrap_or_else(|e| panic!("PHP {}: {e}", r.version));
            assert!(manager
                .php_versions()
                .iter()
                .any(|p| p.version == r.version));
        }
        assert_eq!(manager.cfg.settings.php, default);
    }

    #[test]
    fn independent_php_updates_keep_verified_builds_on_failure() {
        let mut list = Catalog::default();
        let mut latest = list.php_releases().next().unwrap().clone();
        let old = list.php_alternatives[0].clone();
        let mut changed = old.clone();
        changed.sha256 = "0".repeat(64);
        let mut newer = old.clone();
        let branch = old.version.rsplit_once('.').unwrap().0;
        newer.version = format!("{branch}.999");
        newer.url = old.url.replace(&old.version, &newer.version);
        assert!(refresh_php(&mut latest, &mut list.php_alternatives, vec![Ok(changed)]).is_err());
        assert_eq!(list.php_alternatives[0].sha256, old.sha256);
        refresh_php(
            &mut latest,
            &mut list.php_alternatives,
            vec![Ok(newer.clone())],
        )
        .unwrap();
        assert_eq!(list.php_alternatives[0].version, newer.version);
        assert!(refresh_php(&mut latest, &mut list.php_alternatives, vec![Ok(old)]).is_err());
        assert_eq!(list.php_alternatives[0].version, newer.version);
    }

    #[test]
    #[ignore = "checks the official feed and downloads a real PHP archive"]
    fn live_side_by_side_php() {
        let (_tmp, mut manager, _) = previous();
        let mut list = Catalog::default();
        let latest = &mut list
            .entries
            .iter_mut()
            .find(|(r, _)| r.id == Php)
            .unwrap()
            .0;
        refresh_php(
            latest,
            &mut list.php_alternatives,
            crate::releases::php_releases().unwrap(),
        )
        .unwrap();
        let version = list.php_alternatives[0].version.clone();
        let default = manager.cfg.settings.php.clone();
        manager
            .install_version_with_progress(&list, Php, Some(&version), &|_| true)
            .unwrap();
        assert!(manager
            .php_versions()
            .iter()
            .any(|item| item.version == version));
        assert_eq!(manager.cfg.settings.php, default);
    }
    #[test]
    fn bad_packages_never_replace_installed_build() {
        let (tmp, mut manager, old) = previous();
        let before = fs::read(tmp.path().join("projects.json")).unwrap();
        for files in [ARCHIVE, &["Apache24/bin/httpd.exe"], &["../escape.exe"]] {
            let (mut r, path) = fixture(tmp.path(), files);
            if files == ARCHIVE {
                r.sha256 = "0".repeat(64);
                assert!(manager
                    .install(&r, Some(&path), &|_| true)
                    .unwrap_err()
                    .contains("SHA-256"));
            } else {
                assert!(manager.install(&r, Some(&path), &|_| true).is_err());
            }
            assert!(!r.target(tmp.path()).exists());
            assert!(!tmp.path().join("escape.exe").exists());
            assert_eq!(fs::read(&old).unwrap(), b"original server");
            assert_eq!(fs::read(tmp.path().join("projects.json")).unwrap(), before);
        }
    }
    #[test]
    fn cancelled_extraction_is_never_activated() {
        let (tmp, mut manager, old) = previous();
        let (r, path) = fixture(tmp.path(), ARCHIVE);
        let e = manager
            .install(&r, Some(&path), &|p| p.phase != "extract")
            .unwrap_err();
        assert!(e.contains("cancelled"));
        assert!(!r.target(tmp.path()).exists());
        assert_eq!(Path::new(&manager.cfg.settings.httpd), old);
    }
    #[test]
    fn same_version_repack_is_an_update_and_retains_previous_files() {
        let (tmp, mut manager, _) = previous();
        let (mut r, path) = fixture(tmp.path(), ARCHIVE);
        manager.install(&r, Some(&path), &|_| true).unwrap();
        let first = manager.cfg.settings.httpd.clone();
        let original = r.clone();
        let mut newer = r.clone();
        newer.url = newer.url.replace("261209", "261219");
        r.accept(newer).unwrap();
        assert_eq!(r.info(&manager, "").status, "update");
        assert!(r.accept(original).is_err());
        manager.install(&r, Some(&path), &|_| true).unwrap();
        assert_ne!(manager.cfg.settings.httpd, first);
        assert!(Path::new(&first).is_file());
        assert_eq!(r.info(&manager, "").status, "installed");
    }
    #[test]
    fn successful_update_is_persistent_and_never_downgrades() {
        let (tmp, mut manager, old) = previous();
        let (mut r, path) = fixture(tmp.path(), ARCHIVE);
        assert_eq!(r.info(&manager, "").status, "update");
        manager.install(&r, Some(&path), &|_| true).unwrap();
        drop(manager);
        let manager = Manager::open(tmp.path().to_owned()).unwrap();
        assert_eq!(r.info(&manager, "").status, "installed");
        assert_eq!(
            fs::read(&manager.cfg.settings.httpd).unwrap(),
            b"mock server"
        );
        assert_eq!(fs::read(old).unwrap(), b"original server");
        r.version = "2.4.59".into();
        assert_eq!(r.info(&manager, "").status, "installed");
        assert!(r.info(&manager, "").version.is_empty());
    }
    #[test]
    fn independent_mysql_and_mariadb_runtime_catalogs() {
        let (_tmp, mut manager, _) = previous();
        let list = Catalog::default();
        let (maria, _) = list.entries.iter().find(|(r, _)| r.is_mariadb()).unwrap();
        let (mysql, _) = list
            .entries
            .iter()
            .find(|(r, _)| r.id == Mysql && !r.is_mariadb())
            .unwrap();
        assert!(maria.valid());
        let mut bad = maria.clone();
        bad.sha256.clear();
        assert!(!bad.valid());
        assert!(bad.accept(mysql.clone()).is_err());
        let dir = manager
            .home
            .join("projects")
            .join(&manager.cfg.selected)
            .join("mysql/data");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".liteamp-runtime"), "mysql-8.0.21").unwrap();
        assert!(mysql.migration(&manager).is_some());
        assert!(maria.migration(&manager).is_none());
        manager.cfg.projects[0].mariadb = true;
        assert!(maria.migration(&manager).is_some());
        assert!(mysql.migration(&manager).is_none());
        fs::write(dir.join(".liteamp-runtime"), "mariadb-11.8.8").unwrap();
        assert!(maria.migration(&manager).is_none());
    }

    #[test]
    #[ignore = "downloads and verifies the latest MariaDB archive"]
    fn live_mariadb_update() {
        let (_tmp, mut manager, _) = previous();
        let before = manager.cfg.settings.mysqld.clone();
        let mut list = Catalog::default();
        let (maria, _) = list
            .entries
            .iter_mut()
            .find(|(r, _)| r.is_mariadb())
            .unwrap();
        maria.accept(crate::releases::mariadb().unwrap()).unwrap();
        manager.cfg.settings.mariadbd.clear();
        manager
            .install_version_with_progress(&list, Mysql, Some("mariadb"), &|_| true)
            .unwrap();
        let package = manager
            .runtime_packages(&list)
            .into_iter()
            .find(|pkg| pkg.mariadb)
            .unwrap();
        assert_eq!(package.status, "installed");
        assert!(Path::new(&manager.cfg.settings.mariadbd).is_file());
        assert_eq!(manager.cfg.settings.mysqld, before);
    }

    #[test]
    #[ignore = "downloads a real Apache archive from the vendor"]
    fn live_apache_update() {
        let (_tmp, mut manager, old) = previous();
        let mut list = Catalog::default();
        list.refresh();
        let (r, notice) = &list.entries[0];
        assert!(notice.is_empty(), "{notice}");
        assert_eq!(r.info(&manager, "").status, "update");
        let calls = std::cell::Cell::new(0);
        let cancelled = manager.install_with_progress(&list, Apache, &|p| {
            assert_eq!(p.phase, "download");
            calls.set(calls.get() + 1);
            calls.get() < 2
        });
        assert!(cancelled.unwrap_err().contains("cancelled"));
        assert!(!r.target(&manager.home).exists());
        let phases = std::cell::RefCell::new(Vec::new());
        manager
            .install_with_progress(&list, Apache, &|p| {
                phases.borrow_mut().push(p.phase);
                true
            })
            .unwrap();
        phases.borrow_mut().dedup();
        assert_eq!(phases.into_inner(), ["download", "verify", "extract"]);
        assert_eq!(r.info(&manager, "").status, "installed");
        assert_eq!(fs::read(old).unwrap(), b"original server");
        r.validate_files(&r.target(&manager.home)).unwrap();
    }
}
