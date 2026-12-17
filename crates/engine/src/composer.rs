//! A project snapshot is captured while the workspace is locked. Downloads,
//! PHP probes and Composer itself run outside that lock. No service is started.
use crate::{
    composer_dist as dist, composer_process,
    config::private_dir,
    extensions::{self, Profile},
    Manager, Settings,
};
use serde::Serialize;
#[cfg(test)]
mod tests;
#[cfg(unix)]
use std::fs;
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerStatus {
    installed: Option<String>,
    latest: Option<String>,
    issue: Option<String>,
    directory: String,
    manifest: bool,
    locked: bool,
    php: String,
    version: String,
    php_issue: Option<String>,
}

pub struct ComposerInstaller(PathBuf);

impl ComposerInstaller {
    pub fn install(&self, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<String, String> {
        dist::install(&self.0, progress)
    }
}

pub struct ProjectCli {
    home: PathBuf,
    id: String,
    root: PathBuf,
    settings: Settings,
    profile: Option<Profile>,
}

impl Manager {
    pub fn composer_installer(&self) -> ComposerInstaller {
        ComposerInstaller(self.home.clone())
    }

    pub fn project_cli(&self, project_id: &str) -> Result<ProjectCli, String> {
        let project = self.cfg.project(project_id)?;
        let settings = project.settings(&self.cfg.settings);
        Ok(ProjectCli {
            home: self.home.clone(),
            root: project.root.clone().into(),
            id: project.id.clone(),
            profile: self.cfg.extension_profile(&settings).cloned(),
            settings,
        })
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// LiteAMP can select public/index.php as the web root. Allow precisely one
// conventional public directory below the manifest, never walk up to a
// potentially unrelated parent package.
fn composer_dir(root: &Path) -> &Path {
    if !root.join("composer.json").is_file()
        && root
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| {
                ["public", "web", "htdocs", "public_html"]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n))
            })
    {
        if let Some(parent) = root.parent().filter(|p| p.join("composer.json").is_file()) {
            return parent;
        }
    }
    root
}

// Split arguments, never interpret a shell program. Preserve namespace and
// Windows path separators, including in quoted values such as "C:\My project".
fn arguments(input: &str) -> Result<Vec<String>, String> {
    if input.len() > 8192 || input.chars().any(|c| c.is_control() && c != '\t') {
        return Err("Use a single Composer command of up to 8192 bytes.".into());
    }
    let mut args = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && quote != Some('\'')
            && chars.peek().is_some_and(|&next| {
                (quote.is_none() && (next.is_whitespace() || matches!(next, '"' | '\'')))
                    || quote == Some(next)
            })
        {
            word.push(chars.next().unwrap());
        } else if quote == Some(c) {
            quote = None;
        } else if quote.is_none() && matches!(c, '"' | '\'') {
            quote = Some(c);
        } else if quote.is_none() && c.is_whitespace() {
            if started {
                args.push(std::mem::take(&mut word));
                started = false;
            }
            continue;
        } else {
            word.push(c);
        }
        started = true;
    }
    if quote.is_some() {
        return Err("Close the quoted argument before running Composer.".into());
    }
    if started {
        args.push(word);
    }
    if args
        .first()
        .is_some_and(|s| s.eq_ignore_ascii_case("composer"))
    {
        args.remove(0);
    }
    if args.first().is_none_or(String::is_empty) {
        return Err("Enter a Composer command.".into());
    }
    if let Some(verb) = args.iter().find(|arg| !arg.starts_with('-')) {
        if verb.starts_with("self")
            && ("self-update".starts_with(verb) || "selfupdate".starts_with(verb))
        {
            return Err(
                "Use LiteAMP's Composer update button to verify and install a new release.".into(),
            );
        }
    }
    if args
        .iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--working-dir" || s.starts_with("--working-dir=") || s.starts_with("-d"))
    {
        return Err(
            "Choose the project in LiteAMP instead of overriding its working directory.".into(),
        );
    }
    Ok(args)
}

fn requirements(version: &str, loaded: &std::collections::BTreeSet<String>) -> Option<String> {
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or_default());
    let version = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    if version < (7, 2, 5) {
        return Some("The managed Composer release needs PHP 7.2.5 or later. Choose another PHP build to run Composer.".into());
    }
    let mut missing: Vec<_> = ["phar", "json", "openssl", "filter", "hash"]
        .into_iter()
        .filter(|m| !loaded.contains(*m))
        .collect();
    if !loaded.contains("iconv") && !loaded.contains("mbstring") {
        missing.push("iconv or mbstring");
    }
    (!missing.is_empty()).then(|| {
        format!(
            "Composer needs {} for this PHP build. Check Settings → PHP → Extensions.",
            missing.join(", ")
        )
    })
}

impl ProjectCli {
    fn php(&self) -> &Path {
        Path::new(&self.settings.php)
    }

    fn working_dir(&self) -> Result<&Path, String> {
        if !self.root.is_absolute() || !self.root.is_dir() {
            return Err(
                "The project folder has moved. Check its document root in Projects.".into(),
            );
        }
        Ok(composer_dir(&self.root))
    }

    fn temporary(&self) -> Result<tempfile::TempDir, String> {
        tempfile::Builder::new()
            .prefix("composer-")
            .tempdir_in(&self.home)
            .map_err(err)
    }

    fn ini(&self, dir: &Path) -> Result<Option<PathBuf>, String> {
        let php = self.php();
        if !php.is_absolute() || !php.is_file() {
            return Err("Choose an installed PHP build for this project first.".into());
        }
        let plan = self
            .profile
            .as_ref()
            .map(|p| p.plan(&self.home, &self.settings))
            .transpose()?;
        #[cfg(windows)]
        {
            private_dir(dir)?;
            crate::web::terminal_ini(php, dir, &self.id, self.settings.php_options, plan.as_ref())?;
            Ok(Some(dir.join("php.ini")))
        }
        #[cfg(unix)]
        plan.map(|p| p.write(dir)).transpose()
    }

    pub fn status(&self, check: bool) -> ComposerStatus {
        let dir = composer_dir(&self.root);
        let (installed, mut issue) = match dist::installed(&self.home) {
            Ok(version) => (version, None),
            Err(e) => (None, Some(e)),
        };
        let latest = if check {
            match dist::latest() {
                Ok(version) => Some(version),
                Err(e) => {
                    issue.get_or_insert(e);
                    None
                }
            }
        } else {
            None
        };
        let inspect = || {
            self.working_dir()?;
            let tmp = self.temporary()?;
            let ini = self.ini(tmp.path())?;
            extensions::cli_info(self.php(), ini.as_deref())
        };
        let (version, php_issue) = match inspect() {
            Ok((version, loaded)) => {
                let issue = requirements(&version, &loaded);
                (version, issue)
            }
            Err(e) => (
                crate::php_versions::php_version(&self.settings.php),
                Some(e),
            ),
        };
        ComposerStatus {
            installed,
            latest,
            issue,
            directory: dir.to_string_lossy().into_owned(),
            manifest: dir.join("composer.json").is_file(),
            locked: dir.join("composer.lock").is_file(),
            php: self.settings.php.clone(),
            version,
            php_issue,
        }
    }

    fn verified_phar(&self) -> Result<PathBuf, String> {
        dist::installed(&self.home)?.ok_or("Install Composer in LiteAMP first.")?;
        Ok(dist::phar(&self.home))
    }

    pub fn run(
        &self,
        input: &str,
        cancelled: &AtomicBool,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, String> {
        let args = arguments(input)?;
        let root = self.working_dir()?;
        let phar = self.verified_phar()?;
        // Pin the ini and php alias for the lifetime of this command. Opening
        // another terminal or switching a project's PHP cannot change either.
        let temp = self.temporary()?;
        let ini = self.ini(temp.path())?;
        let (version, loaded) = extensions::cli_info(self.php(), ini.as_deref())?;
        if let Some(e) = requirements(&version, &loaded) {
            return Err(e);
        }
        let mut cmd = Command::new(self.php());
        self.configure(&mut cmd, temp.path(), ini.as_deref(), Some(&phar))?;
        // An explicit working directory also prevents a global Composer
        // use-parent-dir setting from silently selecting a different package.
        cmd.current_dir(root)
            .arg(&phar)
            .args(["--working-dir=.", "--no-interaction", "--no-ansi"])
            .args(args)
            .env("COMPOSER_NO_INTERACTION", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "Never")
            .env("XDEBUG_MODE", "off")
            .env("COMPOSER_ALLOW_XDEBUG", "1");
        composer_process::run(&mut cmd, cancelled, output)
    }

    fn configure(
        &self,
        cmd: &mut Command,
        cli: &Path,
        ini: Option<&Path>,
        phar: Option<&Path>,
    ) -> Result<(), String> {
        extensions::isolated(cmd);
        let mut paths = Vec::new();
        let bin = cli.join("bin");
        if phar.is_some() || (cfg!(unix) && self.php().is_file()) {
            private_dir(&bin)?;
            paths.push(bin.clone());
        }
        if let Some(file) = ini {
            cmd.env("PHPRC", file).env("PHP_INI_SCAN_DIR", "");
        } else {
            cmd.env("XDEBUG_MODE", "off");
        }
        #[cfg(unix)]
        if self.php().is_file() {
            // php8.4 and php8.5 can live together under /usr/bin.
            let staging = tempfile::tempdir_in(&bin).map_err(err)?;
            let alias = staging.path().join("php");
            std::os::unix::fs::symlink(self.php(), &alias).map_err(err)?;
            fs::rename(alias, bin.join("php")).map_err(err)?;
        }
        if let Some(phar) = phar {
            // Use environment values instead of interpolating user paths into
            // a script. Arguments from the app never go through this launcher.
            cmd.env_remove("COMPOSER")
                .env("LITEAMP_COMPOSER_PHAR", phar)
                .env("LITEAMP_COMPOSER_PHP", self.php());
            #[cfg(windows)]
            crate::write_atomic(
                &bin.join("composer.cmd"),
                b"@\"%LITEAMP_COMPOSER_PHP%\" \"%LITEAMP_COMPOSER_PHAR%\" %*\r\n",
            )?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let launcher = bin.join("composer");
                crate::write_atomic(&launcher, b"#!/bin/sh\nexec \"$LITEAMP_COMPOSER_PHP\" \"$LITEAMP_COMPOSER_PHAR\" \"$@\"\n")?;
                fs::set_permissions(launcher, fs::Permissions::from_mode(0o700)).map_err(err)?;
            }
        }
        paths.extend(
            [
                &self.settings.php,
                &self.settings.mysqld,
                &self.settings.postgres,
            ]
            .into_iter()
            .map(Path::new)
            .filter(|path| path.is_file())
            .filter_map(|p| p.parent().map(Path::to_path_buf)),
        );
        let inherited = env::var_os("PATH").unwrap_or_default();
        let path =
            env::join_paths(paths.into_iter().chain(env::split_paths(&inherited))).map_err(err)?;
        cmd.env("PATH", path);
        Ok(())
    }

    pub fn composer_terminal(&self) -> Result<(), String> {
        self.open_terminal(self.working_dir()?, Some(&self.verified_phar()?), false)
    }

    pub(crate) fn terminal(&self, web_running: bool) -> Result<(), String> {
        // A missing or damaged optional Composer installation must never
        // prevent someone from opening the plain project terminal.
        let phar = self.verified_phar().ok().filter(|_| self.php().is_file());
        self.open_terminal(&self.root, phar.as_deref(), web_running)
    }

    fn open_terminal(
        &self,
        root: &Path,
        phar: Option<&Path>,
        web_running: bool,
    ) -> Result<(), String> {
        if !root.is_dir() {
            return Err("The project folder has moved.".into());
        }
        let work = self.home.join("projects").join(&self.id);
        let cli = work.join("cli");
        let web = work.join("web/php.ini");
        let ini = if cfg!(windows) && web_running && web.is_file() {
            Some(web)
        } else if phar.is_some() || self.php().is_file() {
            self.ini(&cli)?
        } else {
            None
        };
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let system = env::var_os("SystemRoot").ok_or("Cannot find the system directory.")?;
            let mut cmd = Command::new(PathBuf::from(system).join("System32/cmd.exe"));
            cmd.arg("/d").creation_flags(0x10);
            cmd
        };
        #[cfg(target_os = "linux")]
        let mut cmd = {
            let mut cmd = Command::new("x-terminal-emulator");
            cmd.arg("--working-directory").arg(root);
            cmd
        };
        #[cfg(target_os = "macos")]
        let mut cmd = Command::new("/usr/bin/open");
        self.configure(&mut cmd, &cli, ini.as_deref(), phar)?;
        #[cfg(target_os = "macos")]
        {
            // An existing Terminal.app does not inherit the caller's environment.
            // Export only the overrides set by configure(), never inherited secrets.
            use std::os::unix::fs::PermissionsExt;
            let quote = |s: &std::ffi::OsStr| -> Result<String, String> {
                let s = s.to_str().ok_or("Use a UTF-8 terminal path.")?;
                Ok(format!("'{}'", s.replace('\'', "'\\''")))
            };
            let script = work.join("terminal.command");
            private_dir(&work)?;
            let mut body = format!("#!/bin/sh\ncd {} || exit 1\n", quote(root.as_os_str())?);
            for (key, value) in cmd.get_envs() {
                let key = key.to_str().ok_or("Invalid environment key.")?;
                body.push_str(&match value {
                    Some(s) => format!("export {key}={}\n", quote(s)?),
                    None => format!("unset {key}\n"),
                });
            }
            body.push_str("exec \"$SHELL\" -i\n");
            crate::write_atomic(&script, body.as_bytes())?;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).map_err(err)?;
            cmd.args(["-a", "Terminal"]).arg(script);
        }
        cmd.current_dir(root)
            .spawn()
            .map_err(|e| format!("Could not open the terminal. {e}"))?;
        Ok(())
    }
}
