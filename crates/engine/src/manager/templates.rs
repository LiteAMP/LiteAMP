//! Project provisioning is serialized with service management. Only a fully
//! configured site becomes visible in projects.json or gets an HTTP listener.
use super::{Action, Manager, ServiceId};
use crate::{config::private_dir, db::Engine, packages::download_file, vault, Project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::{Builder, TempDir};
use uuid::Uuid;

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TemplateId {
    Wordpress,
    Joomla,
    Php,
}
use TemplateId::*;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Template {
    id: TemplateId,
    version: String,
    size: u64,
    min_php: String,
    // Inclusive major.minor branch, regardless of patch level.
    max_php: Option<&'static str>,
    legacy: bool,
    #[serde(skip)]
    hash: String,
}

mod catalog;
mod joomla;
mod updates;
mod wordpress;
use catalog::BUILTINS;
use updates::{archive_url, metadata, version_parts, Release};
pub use updates::{refresh_template_catalog, template_catalog, TemplateCatalog};

impl Template {
    fn from_release(id: TemplateId, release: Release) -> Self {
        let legacy = id == Joomla && release.version.starts_with("3.");
        Self {
            id,
            version: release.version,
            size: release.size,
            min_php: release.min_php,
            max_php: legacy.then_some("7.4"),
            legacy,
            hash: release.checksum,
        }
    }
}

// No Debug or Serialize on this type. The submitted password is used only
// during creation and never becomes part of project metadata or an event.
#[derive(Deserialize)]
pub struct CreateTemplate {
    pub template: TemplateId,
    pub version: String,
    pub parent: String,
    pub folder: String,
    pub project: Project,
    pub admin: String,
    pub email: String,
    pub password: String,
}

#[derive(Clone, Copy, Serialize)]
pub struct TemplateProgress {
    pub phase: &'static str,
    pub received: u64,
    pub total: u64,
}
type Notify<'a> = &'a dyn Fn(TemplateProgress) -> bool;
fn report(
    notify: Notify<'_>,
    phase: &'static str,
    received: u64,
    total: u64,
) -> Result<(), String> {
    if notify(TemplateProgress {
        phase,
        received,
        total,
    }) {
        Ok(())
    } else {
        Err("Project creation cancelled.".into())
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl TemplateId {
    fn name(self) -> &'static str {
        match self {
            Wordpress => "WordPress",
            Joomla => "Joomla",
            Php => "PHP starter",
        }
    }
    fn login(self) -> Option<&'static str> {
        match self {
            Wordpress => Some("wp-admin/"),
            Joomla => Some("administrator/"),
            Php => None,
        }
    }
}
impl CreateTemplate {
    fn validate(&self) -> Result<(), String> {
        if !self.project.id.is_empty() {
            return Err("Templates can only create a new project.".into());
        }
        validate_folder(&self.folder)?;
        if self.template == Php {
            return Ok(());
        }
        if !(3..=30).contains(&self.admin.len())
            || !self.admin.as_bytes()[0].is_ascii_alphabetic()
            || !self
                .admin
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err("Use 3–30 characters for the administrator name. Start with a letter and use letters, numbers, hyphens or underscores.".into());
        }
        let valid_email = self.email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && local.len() <= 64
                && !local.starts_with('.')
                && !local.ends_with('.')
                && !local.contains("..")
                && local
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
                && domain.contains('.')
                && domain.split('.').all(|part| {
                    !part.is_empty()
                        && part.len() <= 63
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
        });
        if self.email.len() > 100 || !valid_email {
            return Err("Enter a valid administrator email address of up to 100 characters, such as admin@example.test.".into());
        }
        let pw = &self.password;
        if !(12..=72).contains(&pw.len())
            || pw.chars().count() < 12
            || pw.trim() != pw
            || pw.chars().any(char::is_control)
            || !pw.bytes().any(|c| c.is_ascii_digit())
            || !pw.bytes().any(|c| c.is_ascii_alphabetic())
        {
            return Err("Use at least 12 characters and at most 72 bytes, with a letter, a number and no surrounding spaces.".into());
        }
        Ok(())
    }
}
fn validate_folder(folder: &str) -> Result<(), String> {
    if folder.is_empty()
        || folder.len() > 64
        || !folder
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || reserved(folder)
    {
        return Err(
            "Choose a folder name with 1–64 letters, numbers, underscores or hyphens.".into(),
        );
    }
    Ok(())
}

fn reserved(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
        })
}

// rand_bytes(0) uses exactly the requested name and fails atomically on
// EEXIST. Never adopt or recursively clean an existing folder.
pub(super) fn reserve(parent: &Path, name: &str) -> Result<TempDir, String> {
    let mut b = Builder::new();
    b.prefix(name).rand_bytes(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        b.permissions(fs::Permissions::from_mode(0o700));
    }
    b.tempdir_in(parent).map_err(|e| {
        format!(
            "Cannot create a fresh folder at {}. {e}",
            parent.join(name).display()
        )
    })
}

impl Template {
    fn archive_path(&self, home: &Path) -> PathBuf {
        home.join("cache/templates").join(format!(
            "{}-{}.zip",
            self.id.name().to_lowercase(),
            self.version
        ))
    }
    fn verified(
        &self,
        mut f: fs::File,
        notify: Notify<'_>,
    ) -> Result<Option<(fs::File, String)>, String> {
        report(notify, "verify", 0, self.size)?;
        if f.metadata().map_err(err)?.len() != self.size {
            return Ok(None);
        }
        // WordPress.org publishes SHA-1 for new ZIPs. Check that independently
        // of the SHA-256 we always compute for reuse of the local file.
        let mut upstream = (self.id == Wordpress && self.hash.len() == 40)
            .then(|| ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY));
        let mut sha = Sha256::new();
        let mut bytes = [0; 32 * 1024];
        loop {
            let len = f.read(&mut bytes).map_err(err)?;
            if len == 0 {
                break;
            }
            sha.update(&bytes[..len]);
            if let Some(ctx) = &mut upstream {
                ctx.update(&bytes[..len]);
            }
        }
        let digest = format!("{:x}", sha.finalize());
        let matches = match upstream {
            Some(ctx) => {
                use std::fmt::Write;
                let mut hash = String::with_capacity(40);
                for byte in ctx.finish().as_ref() {
                    write!(&mut hash, "{byte:02x}").unwrap();
                }
                hash == self.hash
            }
            None => digest == self.hash,
        };
        Ok(matches.then_some((f, digest)))
    }

    fn cached_archive(&self, cache: &Path, notify: Notify<'_>) -> Result<Option<fs::File>, String> {
        let Ok(file) = fs::File::open(cache) else {
            return Ok(None);
        };
        let Some((verified, digest)) = self.verified(file, notify)? else {
            return Ok(None);
        };
        if self.hash.len() == 40 {
            let mut saved = String::new();
            let read = fs::File::open(cache.with_extension("zip.sha256"))
                .and_then(|f| f.take(65).read_to_string(&mut saved));
            if read.is_err() || saved != digest {
                return Ok(None);
            }
        }
        Ok(Some(verified))
    }
    fn archive(&self, home: &Path, notify: Notify<'_>) -> Result<fs::File, String> {
        let cache = self.archive_path(home);
        let folder = cache.parent().unwrap();
        private_dir(folder)?;
        if let Some(verified) = self.cached_archive(&cache, notify)? {
            return Ok(verified);
        }
        let download = tempfile::NamedTempFile::new_in(folder)
            .map_err(err)?
            .into_temp_path();
        download_file(
            &archive_url(self.id, &self.version),
            self.size,
            &download,
            |n| report(notify, "download", n, self.size),
        )?;
        let (file, digest) = self
            .verified(fs::File::open(&download).map_err(err)?, notify)?
            .ok_or("Template checksum or download size mismatch. No code was installed.")?;
        // Continue with the same verified file descriptor even if caching fails.
        if download.persist(&cache).is_ok() && self.hash.len() == 40 {
            let _ = crate::write_atomic(&cache.with_extension("zip.sha256"), digest.as_bytes());
        }
        Ok(file)
    }

    fn extract(&self, file: fs::File, root: &Path, notify: Notify<'_>) -> Result<(), String> {
        let mut zip = zip::ZipArchive::new(file).map_err(err)?;
        let total = zip.len();
        if total == 0 || total > 25000 {
            return Err("Unexpected number of template files.".into());
        }
        let mut remaining = 384 * 1024 * 1024u64;
        for i in 0..total {
            if i % 64 == 0 {
                report(notify, "extract", i as u64, total as u64)?
            }
            let mut entry = zip.by_index(i).map_err(err)?;
            let name = entry.enclosed_name().ok_or("Unsafe template path.")?;
            if entry.is_symlink()
                || entry.name().contains([':', '\\', '\0'])
                || name
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                || entry
                    .name()
                    .split('/')
                    .any(|c| c.ends_with(['.', ' ']) || reserved(c))
            {
                return Err("Unsafe template archive entry.".into());
            }
            if entry.is_dir() {
                continue;
            }
            let relative = if self.id == Wordpress {
                name.strip_prefix("wordpress")
                    .map_err(|_| "Invalid WordPress archive layout.")?
            } else {
                &name
            };
            let target = root.join(relative);
            if !target.starts_with(root) || relative.as_os_str().is_empty() {
                return Err("Invalid destination in archive.".into());
            }
            remaining = remaining
                .checked_sub(entry.size())
                .ok_or("Template exceeds extraction limit.")?;
            fs::create_dir_all(target.parent().unwrap()).map_err(err)?;
            let mut out = fs::File::create_new(&target)
                .map_err(|e| format!("Failed to unpack {}. {e}", relative.display()))?;
            let size = entry.size();
            if std::io::copy(&mut entry.by_ref().take(size + 1), &mut out).map_err(err)? != size {
                return Err("Incomplete template file.".into());
            }
        }
        report(notify, "extract", total as u64, total as u64)?;
        if !root.join("index.php").is_file() {
            return Err("The template is missing its entry point.".into());
        }
        Ok(())
    }
}

fn php_command(php: &str, ini: Option<&Path>) -> Result<Command, String> {
    let binary = Path::new(php);
    if !binary.is_absolute() || !binary.is_file() {
        return Err("Choose the PHP executable in Settings.".into());
    }
    let mut cmd = Command::new(binary);
    // Provisioning uses the same extensions as the site, never the IDE.
    crate::extensions::isolated(&mut cmd).env("XDEBUG_MODE", "off");
    if let Some(ini) = ini {
        cmd.env("PHP_INI_SCAN_DIR", "").arg("-c").arg(ini);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        crate::php_versions::check_legacy_runtime(binary.parent().ok_or("Invalid PHP path.")?)?;
        cmd.creation_flags(0x08000000);
        if ini.is_none() {
            let php_dir = binary.parent().ok_or("Invalid PHP path.")?;
            let ext = php_dir.join("ext");
            cmd.args(["-n", "-d"])
                .arg(format!("extension_dir={}", ext.display()));
            for extension in crate::web::extension_ini(&ext).lines() {
                cmd.arg("-d").arg(extension);
            }
        }
    }
    for option in [
        "memory_limit=256M",
        "display_errors=0",
        "log_errors=0",
        "zend.exception_ignore_args=1",
        "disable_functions=mail",
        "auto_prepend_file=",
        "auto_append_file=",
        "opcache.enable_cli=0",
    ] {
        cmd.arg("-d").arg(option);
    }
    Ok(cmd)
}

impl Template {
    fn check_php(&self, php: &str, site: &str) -> Result<(), String> {
        fn parts(version: &str) -> [u32; 3] {
            let mut parts = version.split('.');
            std::array::from_fn(|_| parts.next().and_then(|s| s.parse().ok()).unwrap_or(0))
        }
        let actual = parts(php);
        if actual >= parts(&self.min_php)
            && self
                .max_php
                .is_none_or(|max| actual[..2] <= parts(max)[..2])
        {
            return Ok(());
        }
        let end = self
            .max_php
            .map_or("or later".to_string(), |max| format!("through {max}.x"));
        Err(format!(
            "{site} needs PHP {} {end}. Choose a compatible PHP build for this project.",
            self.min_php
        ))
    }
}

// A user can upgrade a site in place. Inspect only a short header, without
// loading or executing project code to detect the new requirements.
fn read_header(path: PathBuf) -> Option<String> {
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut header = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(8192)
        .read_to_end(&mut header)
        .ok()?;
    Some(String::from_utf8_lossy(&header).into_owned())
}

fn joomla_major(root: &Path) -> Option<String> {
    let text = read_header(root.join("administrator/manifests/files/joomla.xml"))?;
    let version = text.split_once("<version>")?.1.split_once("</version>")?.0;
    Some(version.trim().split_once('.')?.0.to_owned())
}

fn wordpress_min_php(root: &Path) -> Option<String> {
    let text = read_header(root.join("wp-includes/version.php"))?;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "$required_php_version" {
            let min = value
                .trim()
                .strip_suffix(';')?
                .trim()
                .trim_matches(['\'', '"']);
            return (version_parts(min)? >= [7, 4, 4]).then(|| min.to_owned());
        }
    }
    None
}

pub(super) fn check_runtime(project: &Project, php: &str) -> Result<(), String> {
    match project.template {
        Some(Joomla) => {
            if let Some(major) = joomla_major(Path::new(&project.root)) {
                if let Some(pin) = BUILTINS
                    .iter()
                    .find(|t| t.id == Joomla && t.version.split('.').next() == Some(&major))
                {
                    return pin.check_php(php, &format!("Joomla {major}"));
                }
            }
            Ok(())
        }
        Some(Wordpress) => {
            let mut pin = BUILTINS
                .iter()
                .find(|t| t.id == Wordpress)
                .expect("WordPress template")
                .clone();
            if let Some(min) = wordpress_min_php(Path::new(&project.root)) {
                pin.min_php = min;
            }
            pin.check_php(php, "WordPress")
        }
        _ => Ok(()),
    }
}

fn preflight(php: &str, ini: Option<&Path>, template: &Template) -> Result<(), String> {
    let extensions: &[&str] = match template.id {
        Joomla => &["mysqli", "mbstring", "xml", "SimpleXML", "zlib", "json"],
        Wordpress => &["mysqli", "json"],
        Php => return Ok(()),
    };
    // Probe the actual project runtime, including custom binaries which have
    // no version in the inventory. Never interpolate user input into PHP.
    let out = php_command(php, ini)?
        .args(["-r", "echo PHP_MAJOR_VERSION, '.', PHP_MINOR_VERSION, '.', PHP_RELEASE_VERSION, '/', implode(',',get_loaded_extensions());"])
        .output()
        .map_err(err)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let name = format!("{} {}", template.id.name(), template.version);
    let (version, modules) = stdout
        .trim()
        .split_once('/')
        .filter(|_| out.status.success())
        .ok_or_else(|| {
            format!("Could not check PHP for {name}. Verify the selected PHP executable.")
        })?;
    template.check_php(version, &name)?;
    let missing = extensions
        .iter()
        .copied()
        .filter(|ext| !modules.split(',').any(|m| m.eq_ignore_ascii_case(ext)))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "Enable the missing PHP extensions for {name} in Settings ({}).",
            missing.join(", ")
        ));
    }
    Ok(())
}

fn bootstrap(
    request: &CreateTemplate,
    php: &str,
    ini: Option<&Path>,
    site: &Project,
    db: &crate::Credentials,
    work: &Path,
) -> Result<(), String> {
    let code = match request.template {
        Joomla => include_str!("../../templates/joomla.php"),
        Wordpress => include_str!("../../templates/wordpress.php"),
        Php => return Ok(()),
    };
    let mut script = Builder::new()
        .suffix(".php")
        .tempfile_in(work)
        .map_err(err)?;
    script.write_all(code.as_bytes()).map_err(err)?;
    let script = script.into_temp_path();
    let data = serde_json::json!({
        "version":request.version,"root":site.root,"url":site.address().trim_end_matches('/'),"title":site.name,
        "admin":request.admin,"email":request.email,"password":request.password,
        "db":db,"smtpPort":if site.mail{site.mail_port}else{0}
    });
    // Secrets travel through an anonymous pipe, never the process arguments,
    // environment, installer file, activity log, or browser URL.
    let mut child = php_command(php, ini)?
        .arg(&script)
        .current_dir(&site.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let send = serde_json::to_writer(child.stdin.take().unwrap(), &data);
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline && send.is_ok() => {
                std::thread::sleep(Duration::from_millis(80))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Site setup was interrupted or timed out. Check PHP and database settings."
                        .into(),
                );
            }
        }
    }
    let out = child.wait_with_output().map_err(err)?;
    if !out.status.success() || String::from_utf8_lossy(&out.stdout).trim() != "LITEAMP_OK" {
        // Forward only one of the fixed, audited messages in our own installer.
        let stderr = String::from_utf8_lossy(&out.stderr);
        let msg = stderr.trim();
        if !msg.is_empty()
            && msg.len() <= 180
            && !msg.contains(['\n', '\r'])
            && code
                .lines()
                .any(|s| s.trim_end().ends_with(&format!("= '{msg}';")))
        {
            return Err(msg.into());
        }
        return Err(format!("{} setup failed. Verify PHP extensions, database permissions and administrator details.",request.template.name()));
    }
    Ok(())
}

impl Manager {
    pub fn admin_url(&mut self) -> Result<String, String> {
        let path = self
            .cfg
            .current()
            .template
            .and_then(TemplateId::login)
            .ok_or("This project does not have a CMS login.")?;
        Ok(format!("{}{path}", self.url()?))
    }

    pub(super) fn project_destination(
        &self,
        location: &str,
        folder: &str,
    ) -> Result<PathBuf, String> {
        validate_folder(folder)?;
        let parent = Path::new(location);
        if !parent.is_absolute() || !parent.is_dir() || location.chars().any(char::is_control) {
            return Err("Choose an existing local parent folder.".into());
        }
        let base = fs::canonicalize(parent).map_err(err)?;
        let dest = base.join(folder);
        let private = fs::canonicalize(&self.home).map_err(err)?;
        if dest.starts_with(&private) || private.starts_with(&dest) {
            return Err("Choose a folder outside LiteAMP’s private workspace.".into());
        }
        for p in self.cfg.projects.iter().chain(&self.cfg.archived) {
            let root = fs::canonicalize(&p.root).unwrap_or_else(|_| PathBuf::from(&p.root));
            if dest.starts_with(&root)
                || root.starts_with(&dest)
                || parent.join(folder) == Path::new(&p.root)
            {
                return Err("Choose a location separate from your other projects.".into());
            }
        }
        match fs::symlink_metadata(&dest){
            Ok(_)=>return Err("That destination already exists. Choose a new folder name to keep the existing files safe.".into()),
            Err(e) if e.kind()!=std::io::ErrorKind::NotFound=>return Err(err(e)),
            _=>{}
        }
        #[cfg(windows)]
        let base = {
            let s = base
                .to_str()
                .ok_or("Choose a local folder with a UTF-8 path.")?;
            if s.starts_with(r"\\?\UNC\") {
                return Err("Choose a local folder.".into());
            }
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(s))
        };
        Ok(base)
    }

    pub fn create_template(
        &mut self,
        request: CreateTemplate,
        notify: Notify<'_>,
    ) -> Result<(), String> {
        request.validate()?;
        let template = request.template.select(&self.home, &request.version)?;
        let parent = self.project_destination(&request.parent, &request.folder)?;
        let cms = template.id != Php;
        let mut p = request.project.clone();
        p.id = Uuid::new_v4().simple().to_string();
        p.name = p.name.trim().to_owned();
        p.root = parent
            .join(&request.folder)
            .to_str()
            .ok_or("Choose a UTF-8 destination.")?
            .to_owned();
        p.normalize_hosts();
        p.mysql = cms;
        p.postgresql = false;
        p.template = Some(template.id);
        p.admin_user = if cms {
            request.admin.clone()
        } else {
            String::new()
        };
        let mut cfg = self.cfg.clone();
        cfg.projects.push(p.clone());
        cfg.selected = p.id.clone();
        cfg.validate()?;
        if let Some(runtime) = &p.php_runtime {
            runtime.validate()?;
        }
        let settings = p.settings(&cfg.settings);
        for (name, file, needed) in [
            ("Apache", &settings.httpd, true),
            ("PHP", &settings.php, true),
            ("PHP-FPM", &settings.fpm, cfg!(unix)),
            (p.mysql_name(), &settings.mysqld, cms),
        ] {
            if needed && (!Path::new(file).is_absolute() || !Path::new(file).is_file()) {
                return Err(format!(
                    "Set up {name} in Settings before creating this project."
                ));
            }
        }
        let check_ports = || {
            for (name, port, used) in [
                ("HTTP", p.port, true),
                ("HTTPS", p.https_port, p.https),
                ("Mail", p.mail_port, p.mail),
                (p.mysql_name(), settings.mysql_port, cms),
            ] {
                if used && !self.router.available(port, &p.host) {
                    return Err(format!(
                        "{name} port {port} is busy or restricted. Choose another port."
                    ));
                }
            }
            Ok::<(), String>(())
        };
        check_ports()?;
        let plan = cfg.extension_plan(&self.home, &settings)?;
        let temporary = plan
            .as_ref()
            .map(|_| tempfile::tempdir_in(&self.home))
            .transpose()
            .map_err(err)?;
        let ini = plan
            .as_ref()
            .zip(temporary.as_ref())
            .map(|(p, tmp)| p.write(tmp.path()))
            .transpose()?;
        preflight(&settings.php, ini.as_deref(), &template)?;
        let archive = if cms {
            Some(template.archive(&self.home, notify)?)
        } else {
            None
        };
        let site = reserve(&parent, &request.folder)?;
        self.check_root(&p)?;
        if let Some(file) = archive {
            template.extract(file, site.path(), notify)?;
            let ignore = if template.id == Wordpress {
                "/wp-config.php\n"
            } else {
                "/configuration.php\n"
            };
            fs::File::create_new(site.path().join(".gitignore"))
                .and_then(|mut f| f.write_all(ignore.as_bytes()))
                .map_err(err)?;
        } else {
            report(notify, "extract", 0, 1)?;
            let body = include_str!("../../templates/starter.php").replace(
                "@TITLE@",
                &p.name
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace('\'', "&#39;"),
            );
            fs::File::create_new(site.path().join("index.php"))
                .and_then(|mut f| f.write_all(body.as_bytes()))
                .map_err(err)?;
        }

        let projects = self.home.join("projects");
        private_dir(&projects)?;
        let work = reserve(&projects, &p.id)?;
        let account = if cms {
            let entry = vault::entry(&p.id, Engine::MySql)?;
            if !matches!(entry.get_password(), Err(keyring::Error::NoEntry)) {
                return Err("Cannot reserve a new database credential. Unlock the system credential store and retry.".into());
            }
            Some(entry)
        } else {
            None
        };

        // A download can take time. Recheck without stopping unrelated sites.
        check_ports()?;
        // Temporarily select the new config under the workspace mutex. The
        // database and HTTP stack reuse the normal lifecycle and port checks.
        let original = std::mem::replace(&mut self.cfg, cfg);
        let result = (|| {
            if cms {
                report(notify, "database", 0, 0)?;
                self.control(Action::Start, Some(ServiceId::Mysql), None)?;
                let db = self.credentials(ServiceId::Mysql)?;
                report(notify, "configure", 0, 0)?;
                bootstrap(
                    &request,
                    &settings.php,
                    ini.as_deref(),
                    &p,
                    &db,
                    work.path(),
                )?;
            }
            report(notify, "start", 0, 0)?;
            self.control(Action::Start, None, None)?;
            self.cfg.persist(&self.home)
        })();

        if let Err(e) = result {
            let stopped = self.control(Action::Stop, None, None);
            self.stacks.remove(&p.id);
            self.cfg = original;
            self.logs.remove(&p.id);
            self.inboxes.retain(|(id, _)| id != &p.id);
            if stopped.is_err() {
                let _ = site.keep();
                let _ = work.keep();
                return Err(format!(
                    "{e} Shutdown was incomplete, so the new files were kept at {}.",
                    p.root
                ));
            }
            if let Some(item) = account {
                let _ = item.delete_credential();
            }
            let work_result = work.close();
            if site.close().is_err() || work_result.is_err() {
                return Err(format!(
                    "{e} Cleanup was incomplete. Check {} before retrying.",
                    p.root
                ));
            }
            return Err(e);
        }
        let _ = site.keep();
        let _ = work.keep();
        let name = format!("{} {}", template.id.name(), template.version);
        self.record("LiteAMP", format!("{} project created.", name.trim_end()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    fn newest(id: TemplateId) -> Template {
        BUILTINS.iter().find(|t| t.id == id).unwrap().clone()
    }

    fn fresh(id: TemplateId) -> (TempDir, Manager, CreateTemplate) {
        let tmp = Builder::new()
            .prefix("LiteAMP template ")
            .tempdir()
            .unwrap();
        let mut workspace = Manager::open(tmp.path().join("private")).unwrap();
        let sockets = [(); 4].map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
        let [http, db, smtp, https] = sockets.each_ref().map(|s| s.local_addr().unwrap().port());
        workspace.cfg.settings.mysql_port = db;
        if [http, db, smtp, https].contains(&workspace.cfg.settings.postgres_port) {
            workspace.cfg.settings.postgres_port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
        }
        workspace.cfg.persist(&workspace.home).unwrap();
        let mut project = workspace.cfg.current().clone();
        project.id.clear();
        project.name = "Local demo".into();
        project.host = "demo.localhost".into();
        project.mail = true;
        project.mail_port = smtp;
        project.port = http;
        project.https_port = https;
        project.root.clear();
        let request = CreateTemplate {
            template: id,
            version: newest(id).version,
            parent: tmp.path().to_str().unwrap().into(),
            folder: "local-demo".into(),
            project,
            admin: "localeditor".into(),
            email: "admin@example.test".into(),
            password: format!("A9!{}", Uuid::new_v4().simple()),
        };
        (tmp, workspace, request)
    }

    #[test]
    fn catalog_publishes_distinct_verified_versions_in_default_order() {
        let root = tempfile::tempdir().unwrap();
        let public = serde_json::to_value(template_catalog(root.path(), root.path())).unwrap();
        let entries = public["templates"].as_array().unwrap();
        let mut paths = std::collections::HashSet::new();
        assert_eq!(entries.len(), BUILTINS.len());
        for (pin, entry) in BUILTINS.iter().zip(entries) {
            assert_eq!(entry["version"], pin.version);
            assert_eq!(entry["minPhp"], pin.min_php);
            assert_eq!(entry["maxPhp"], serde_json::json!(pin.max_php));
            assert_eq!(entry["legacy"], pin.legacy);
            assert!(entry.get("url").is_none() && entry.get("hash").is_none());
            assert_eq!(
                pin.id.select(root.path(), &pin.version).unwrap().hash,
                pin.hash
            );
            assert!(paths.insert(pin.archive_path(root.path())));
            if pin.id != Php {
                let url = archive_url(pin.id, &pin.version);
                assert!(pin.size > 0 && url.starts_with("https://") && url.contains(&pin.version));
                assert!(pin.hash.len() == 64 && pin.hash.bytes().all(|b| b.is_ascii_hexdigit()));
            }
        }
        for id in [Wordpress, Joomla] {
            let releases = BUILTINS
                .iter()
                .filter(|t| t.id == id)
                .map(|t| {
                    t.version
                        .split('.')
                        .map(|p| p.parse::<u32>().unwrap())
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            assert!(releases.len() > 1 && !newest(id).legacy);
            assert!(releases.windows(2).all(|p| p[0][..2] > p[1][..2]));
        }
    }

    #[test]
    fn rejects_unknown_or_mismatched_versions_before_installing() {
        let (tmp, mut w, mut r) = fresh(Joomla);
        let before = w.cfg.selected.clone();
        let path = tmp.path().join(&r.folder);
        for invalid in [
            "",
            "latest",
            "../../site",
            "https://example.test/x.zip",
            &newest(Wordpress).version,
        ] {
            assert!(Joomla.select(&w.home, invalid).is_err());
        }
        assert!(Php.select(&w.home, &newest(Joomla).version).is_err());
        assert!(Wordpress.select(&w.home, "3.10.12").is_err());
        r.version = newest(Wordpress).version;
        assert!(w
            .create_template(r, &|_| panic!("unexpected deployment"))
            .unwrap_err()
            .contains("version"));
        assert_eq!(w.cfg.selected, before);
        assert!(!path.exists() && !w.running());
    }

    #[test]
    fn wordpress_runtime_reads_the_installed_requirement_after_an_upgrade() {
        let (tmp, _w, r) = fresh(Wordpress);
        let mut project = r.project;
        project.template = Some(Wordpress);
        project.root = r.parent;
        let path = tmp.path().join("wp-includes/version.php");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "<?php\n$required_php_version = '7.4';").unwrap();
        assert!(check_runtime(&project, "7.4.3").is_err());
        assert!(check_runtime(&project, "7.4.33").is_ok());
        fs::write(&path, "<?php\n$required_php_version = '8.2';").unwrap();
        assert!(check_runtime(&project, "8.1.33").is_err());
        assert!(check_runtime(&project, "8.2.0").is_ok());
    }

    #[test]
    fn joomla_runtime_follows_installed_major_even_after_upgrade() {
        let (tmp, _w, r) = fresh(Joomla);
        let mut project = r.project;
        project.template = Some(Joomla);
        project.root = r.parent;
        let manifest = tmp.path().join("administrator/manifests/files/joomla.xml");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        let install =
            |version| fs::write(&manifest, format!("<version>{version}</version>")).unwrap();
        install("3.10.12");
        assert!(check_runtime(&project, "7.4.3").is_err());
        assert!(check_runtime(&project, "7.4.4").is_ok());
        assert!(check_runtime(&project, "7.4.33").is_ok());
        assert!(check_runtime(&project, "8.0.0").is_err());
        install("5.4.13");
        assert!(check_runtime(&project, "8.0.30").is_err());
        assert!(check_runtime(&project, "8.1.0").is_ok());
        install("6.3.0");
        assert!(check_runtime(&project, "8.2.30").is_err());
        assert!(check_runtime(&project, "8.3.0").is_ok());
    }

    #[test]
    fn reject_existing_folder_before_any_download() {
        let (tmp, mut w, r) = fresh(Wordpress);
        let path = tmp.path().join(&r.folder);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("index.php"), b"my site").unwrap();
        let before = w.cfg.selected.clone();
        assert!(w
            .create_template(r, &|_| panic!("unexpected deployment"))
            .unwrap_err()
            .contains("already exists"));
        assert_eq!(w.cfg.selected, before);
        assert_eq!(fs::read(path.join("index.php")).unwrap(), b"my site");
        assert!(reserve(tmp.path(), "local-demo").is_err());
    }

    #[test]
    fn rejects_damaged_releases_and_unsafe_archives() {
        let root = tempfile::tempdir().unwrap();
        let template = newest(Joomla);
        let archive = root.path().join("fixture.zip");
        let notify = |_: TemplateProgress| true;
        fs::write(&archive, b"broken").unwrap();
        let same_length = Template {
            size: 6,
            ..template.clone()
        };
        assert!(same_length
            .verified(fs::File::open(&archive).unwrap(), &notify)
            .unwrap()
            .is_none());
        let site = reserve(root.path(), "site").unwrap();
        for path in ["../outside", r"sub\file", "nul.php", "index.php:payload"] {
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            for name in ["index.php", path] {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"example").unwrap();
            }
            drop(zip.finish().unwrap());
            let temp = tempfile::tempdir_in(site.path()).unwrap();
            assert!(template
                .extract(fs::File::open(&archive).unwrap(), temp.path(), &notify)
                .is_err());
            assert!(!site.path().join("outside").exists());
        }
    }

    #[test]
    fn validates_template_inputs_and_paths() {
        let (_tmp, w, mut r) = fresh(Joomla);
        for folder in [
            "../php", "sub/dir", "foo\\bar", "E:wp", "nul", "con", ".", "COM3", "",
        ] {
            r.folder = folder.into();
            assert!(r.validate().is_err());
        }
        r.folder = "safe-123".into();
        assert!(r.validate().is_ok());
        r.parent = w.home.to_string_lossy().into_owned();
        assert!(w.project_destination(&r.parent, &r.folder).is_err());
        r.email = "not-an-email".into();
        assert!(r.validate().is_err());
        r.email = "admin@example.test".into();
        r.password = "weak".into();
        assert!(r.validate().is_err());
    }
    #[test]
    fn cancellation_keeps_workspace_and_destination_untouched() {
        let (tmp, mut w, r) = fresh(Php);
        let old = w.cfg.selected.clone();
        let path = tmp.path().join(&r.folder);
        let binary = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        w.cfg.settings.httpd = binary.clone();
        w.cfg.settings.php = binary.clone();
        w.cfg.settings.fpm = binary;
        assert!(w
            .create_template(r, &|p| p.phase != "start")
            .unwrap_err()
            .contains("cancelled"));
        assert!(!path.exists());
        assert_eq!(w.cfg.selected, old);
        assert!(!w.running());
    }
    fn localhost(p: &Project, request: &str) -> (String, String) {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, p.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(45)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut bytes = vec![];
        stream.read_to_end(&mut bytes).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (head.to_owned(), body.to_owned())
    }

    fn get(p: &Project, path: &str) -> String {
        let (head, body) = localhost(
            p,
            &format!(
                "GET {path} HTTP/1.0\r\nHost: {}:{}\r\nConnection: close\r\n\r\n",
                p.host, p.port
            ),
        );
        assert!(
            head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200"),
            "unexpected {} on {path}",
            head.lines().next().unwrap()
        );
        assert!(
            !body.contains("Fatal error")
                && !body.contains("Warning:")
                && !body.contains("Deprecated:"),
            "PHP diagnostic on {path}"
        );
        body
    }

    // Use the newly created test user's normal login form. Never print
    // the request, the session cookies or private response contents.
    fn check_wordpress_login(p: &Project, password: &str) {
        let encoded = password
            .bytes()
            .map(|b| format!("%{b:02X}"))
            .collect::<String>();
        let form = format!("log={}&pwd={encoded}&wp-submit=Log+In", p.admin_user);
        let (head, _) = localhost(p, &format!(
            "POST /wp-login.php HTTP/1.0\r\nHost: {}:{}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            p.host, p.port, form.len(), form
        ));
        assert!(
            head.lines().next().unwrap().contains(" 302 "),
            "WordPress login did not redirect"
        );
        let cookies = head
            .lines()
            .filter_map(|line| line.strip_prefix("Set-Cookie: "))
            .filter_map(|line| line.split_once(';').map(|(value, _)| value))
            .filter(|value| value.starts_with("wordpress_"))
            .collect::<Vec<_>>()
            .join("; ");
        assert!(
            cookies.contains("wordpress_logged_in_"),
            "WordPress login did not set a session cookie"
        );
        let (_, dashboard) = localhost(p, &format!(
            "GET /wp-admin/ HTTP/1.0\r\nHost: {}:{}\r\nCookie: {cookies}\r\nConnection: close\r\n\r\n",
            p.host, p.port
        ));
        assert!(
            dashboard.contains("Dashboard") && dashboard.contains("wp-admin-bar-logout"),
            "WordPress dashboard missing"
        );
    }

    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if let Ok(item) = vault::entry(&self.0, Engine::MySql) {
                let _ = item.delete_credential();
            }
        }
    }
    fn roundtrip(template: Template) {
        roundtrip_database(template, false)
    }

    fn roundtrip_database(template: Template, mariadb: bool) {
        let id = template.id;
        let (tmp, mut w, mut r) = fresh(id);
        r.project.mariadb = mariadb;
        if mariadb {
            // The wizard should work even on a machine without Oracle MySQL.
            w.cfg.settings.mysqld.clear();
        }
        r.version = template.version.clone();
        if let Some(dir) = std::env::var_os("LITEAMP_TEMPLATE_ARCHIVES") {
            if id != Php {
                let path = template.archive_path(&w.home);
                private_dir(path.parent().unwrap()).unwrap();
                fs::copy(Path::new(&dir).join(path.file_name().unwrap()), &path).unwrap();
            }
        }
        let secret = r.password.clone();
        let parent = r.parent.clone();
        let mut phases = std::collections::BTreeSet::new();
        let observed = std::cell::RefCell::new(&mut phases);
        w.create_template(r, &|ev| {
            if observed.borrow_mut().insert(ev.phase) {
                eprintln!("{id:?} {} {}", template.version, ev.phase)
            }
            true
        })
        .unwrap();
        let p = w.cfg.current().clone();
        let _cleanup = Cleanup(p.id.clone());
        assert_eq!(p.template, Some(id));
        assert!(Path::new(&p.root).starts_with(tmp.path()));
        assert_eq!(p.mysql, id != Php);
        assert_eq!(p.mariadb, mariadb);
        if mariadb {
            assert!(w.snapshot().mysql_initialized);
            assert!(
                fs::read_to_string(w.work().join("mysql/data/.liteamp-runtime"))
                    .unwrap()
                    .starts_with("mariadb-")
            );
        }
        assert!(w.snapshot().mail_running);
        assert_eq!(w.url().unwrap(), p.address());
        assert!(!serde_json::to_string(&w.snapshot())
            .unwrap()
            .contains(&secret));
        let config_file = w.home.join("projects.json");
        assert!(!fs::read_to_string(&config_file).unwrap().contains(&secret));
        let home_page = get(&p, "/");
        assert!(
            home_page.contains("Local demo"),
            "The home page should have the chosen site title."
        );
        if id != Php {
            let (manifest, expected) = if id == Wordpress {
                (
                    "wp-includes/version.php",
                    format!("$wp_version = '{}';", template.version),
                )
            } else {
                (
                    "administrator/manifests/files/joomla.xml",
                    format!("<version>{}</version>", template.version),
                )
            };
            assert!(fs::read_to_string(Path::new(&p.root).join(manifest))
                .unwrap()
                .contains(&expected));
            let db = w.credentials(ServiceId::Mysql).unwrap();
            assert!(!fs::read_to_string(&config_file)
                .unwrap()
                .contains(&db.password));
            assert_eq!(
                w.admin_url().unwrap(),
                format!("{}{}", p.address(), id.login().unwrap())
            );
            let admin_path = if id == Wordpress {
                "/wp-login.php"
            } else {
                "/administrator/"
            };
            let login = get(&p, admin_path);
            assert!(login.contains("password"), "admin login form missing");
            if id == Wordpress {
                check_wordpress_login(&p, &secret);
            }
            let config = fs::read_to_string(Path::new(&p.root).join(if id == Wordpress {
                "wp-config.php"
            } else {
                "configuration.php"
            }))
            .unwrap();
            assert!(!config.contains(&secret) && config.contains(&db.database));
            assert!(!Path::new(&p.root).join("installation").exists());
        } else {
            // A rejected "Stop & create" should leave this running site available.
            let (_, _, mut next) = fresh(Php);
            next.parent = parent.clone();
            next.folder = "local-demo".into();
            assert!(w.create_template(next, &|_| true).is_err());
            assert_eq!(w.url().unwrap(), p.address());
            assert!(get(&p, "/").contains("Local demo"));
        }
        w.control(Action::Stop, None, None).unwrap();
        let private = w.home.clone();
        drop(w);
        let mut reopened = Manager::open(private).unwrap();
        assert_eq!(reopened.cfg.current(), &p);
        assert!(reopened.cfg.current().root.starts_with(&parent));
        reopened.control(Action::Start, None, None).unwrap();
        assert!(get(&p, "/").contains("Local demo"));
        reopened.control(Action::Stop, None, None).unwrap();
    }
    #[test]
    #[ignore = "requires managed Apache, PHP and MySQL, downloads WordPress unless a test archive is supplied"]
    fn real_wordpress() {
        for template in BUILTINS.iter().filter(|t| t.id == Wordpress) {
            roundtrip(template.clone());
        }
    }
    #[test]
    #[ignore = "requires Apache, PHP, MariaDB, the OS credential store and a WordPress archive or Internet access"]
    fn real_wordpress_mariadb() {
        roundtrip_database(newest(Wordpress), true);
    }
    #[test]
    #[ignore = "requires Apache, PHP, MariaDB, the OS credential store and a Joomla archive or Internet access"]
    fn real_joomla_mariadb() {
        roundtrip_database(newest(Joomla), true);
    }
    #[test]
    #[ignore = "requires managed Apache, PHP and MySQL, downloads Joomla unless a test archive is supplied"]
    fn real_joomla() {
        for template in BUILTINS.iter().filter(|t| t.id == Joomla && !t.legacy) {
            roundtrip(template.clone());
        }
    }
    #[test]
    #[ignore = "requires Apache, PHP 7.4 and MySQL, downloads Joomla 3 unless a test archive is supplied"]
    fn joomla3_roundtrip() {
        roundtrip(
            Joomla
                .select(tempfile::tempdir().unwrap().path(), "3.10.12")
                .unwrap(),
        );
    }
    #[test]
    #[ignore = "requires Apache, PHP, MySQL, template archives and the OS credential store"]
    fn managed_cms_port_changes() {
        for id in [Joomla, Wordpress] {
            let template = newest(id);
            eprintln!("Testing {id:?} {} database ports", template.version);
            let (_tmp, mut w, r) = fresh(id);
            if let Some(dir) = std::env::var_os("LITEAMP_TEMPLATE_ARCHIVES") {
                let path = template.archive_path(&w.home);
                private_dir(path.parent().unwrap()).unwrap();
                fs::copy(Path::new(&dir).join(path.file_name().unwrap()), &path).unwrap();
            }
            w.create_template(r, &|_| true).unwrap();
            let site = w.cfg.current().clone();
            let _cleanup = Cleanup(site.id.clone());
            let file = Path::new(&site.root).join(if id == Joomla {
                "configuration.php"
            } else {
                "wp-config.php"
            });
            let original = w.cfg.settings.mysql_port;
            let check = |w: &Manager, port: u16| {
                assert!(fs::read_to_string(&file)
                    .unwrap()
                    .contains(&format!("127.0.0.1:{port}")));
                assert_eq!(w.credentials(ServiceId::Mysql).unwrap().port, port);
                assert!(get(&site, "/").contains("Local demo"));
            };
            check(&w, original);
            let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = busy.local_addr().unwrap().port();
            let mut edit = site.clone();
            edit.mysql_port = Some(port);
            assert!(w.save_project_ports(edit.clone()).is_err());
            check(&w, original);
            drop(busy);
            // Fail the final write after the new listener and CMS file are
            // ready. Both must be rolled back to the old, usable endpoint.
            let config = w.home.join("projects.json");
            let backup = w.home.join("saved-settings");
            fs::rename(&config, &backup).unwrap();
            fs::create_dir(&config).unwrap();
            assert!(w.save_project_ports(edit.clone()).is_err());
            fs::remove_dir(&config).unwrap();
            fs::rename(backup, config).unwrap();
            check(&w, original);
            w.site_snapshot("Original port").unwrap();
            let snapshot = w.site_snapshots().unwrap().remove(0);
            assert!(!snapshot.databases.is_empty());
            w.save_project_ports(edit.clone()).unwrap();
            check(&w, port);
            // Import the original SQL and files onto the new listener. The
            // CMS should still query the live site through its project pin.
            w.site_restore(&snapshot.id).unwrap();
            assert!(w.snapshot().cms_warning.is_none());
            check(&w, port);
            // A project from a previous version may have an out-of-date host.
            let updated = fs::read_to_string(&file).unwrap();
            let stale = updated.replace(
                &format!("127.0.0.1:{port}"),
                &format!("127.0.0.1:{original}"),
            );
            fs::write(&file, stale).unwrap();
            w.sync_cms_port(&site.id).unwrap();
            check(&w, port);
            edit.mysql_port = None;
            w.save_project_ports(edit).unwrap();
            check(&w, original);
            w.stop_all().unwrap();
            let mut settings = w.cfg.settings.clone();
            settings.mysql_port = port;
            w.save_settings(settings).unwrap();
            w.control(Action::Start, None, None).unwrap();
            check(&w, port);
            w.stop_all().unwrap();
            w.remove(site.id.clone()).unwrap();
            let mut settings = w.cfg.settings.clone();
            settings.mysql_port = original;
            w.save_settings(settings).unwrap();
            let mut draft = site.clone();
            draft.id.clear();
            draft.mysql = false;
            // Fail the final write during reattachment. The configuration
            // file and archived project must both remain available for retry.
            let config = w.home.join("projects.json");
            let backup = w.home.join("saved-settings");
            fs::rename(&config, &backup).unwrap();
            fs::create_dir(&config).unwrap();
            assert!(w.save_project(draft.clone()).is_err());
            fs::remove_dir(&config).unwrap();
            fs::rename(backup, config).unwrap();
            assert!(w.archived_project(&draft.root).is_some());
            assert!(fs::read_to_string(&file)
                .unwrap()
                .contains(&format!("127.0.0.1:{port}")));
            w.save_project(draft).unwrap();
            assert_eq!(w.cfg.selected, site.id);
            assert!(w.cfg.current().mysql);
            assert!(w.snapshot().cms_warning.is_none());
            w.control(Action::Start, None, None).unwrap();
            check(&w, original);
            w.stop_all().unwrap();
        }
    }

    #[test]
    #[ignore = "requires Apache, PHP, MySQL and the OS credential store"]
    fn cloned_cms_sites_and_recovery() {
        for id in [Wordpress, Joomla] {
            let template = newest(id);
            eprintln!("Testing {id:?} {}", template.version);
            let (_tmp, mut w, r) = fresh(id);
            if let Some(dir) = std::env::var_os("LITEAMP_TEMPLATE_ARCHIVES") {
                let path = template.archive_path(&w.home);
                private_dir(path.parent().unwrap()).unwrap();
                fs::copy(Path::new(&dir).join(path.file_name().unwrap()), &path).unwrap();
            }
            let password = r.password.clone();
            let parent = r.parent.clone();
            w.create_template(r, &|_| true).unwrap();
            let source = w.cfg.current().clone();
            let _source_cleanup = Cleanup(source.id.clone());
            let mysql = ServiceId::Mysql;
            let old = w.credentials(mysql).unwrap();
            w.db_snapshot(mysql, "Installed").unwrap();
            let db_key = w.db_snapshots(mysql).unwrap().pop().unwrap().id;
            w.db_restore(mysql, &db_key).unwrap();
            assert!(w.targets(&source.id).web);
            assert!(get(&source, "/").contains("Local demo"));
            let probe = Path::new(&source.root).join("snapshot.txt");
            fs::write(&probe, "original").unwrap();
            w.site_snapshot("Working site").unwrap();
            let first = w.site_snapshots().unwrap().pop().unwrap();
            assert_eq!(first.databases, ["MySQL"]);
            fs::write(&probe, "different").unwrap();
            w.db_query(mysql, "CREATE TABLE temporary_data (n INT)")
                .unwrap();
            w.site_restore(&first.id).unwrap();
            assert_eq!(fs::read(&probe).unwrap(), b"original");
            assert!(!w
                .db_tables(mysql)
                .unwrap()
                .iter()
                .any(|t| t == "temporary_data"));
            assert!(get(&source, "/").contains("Local demo"));
            let activity = std::sync::Mutex::new(Vec::new());
            w.clone_site_with_progress(
                "Copy",
                &parent,
                "new-site",
                "new-site.localhost",
                &|event| activity.lock().unwrap().push(event),
            )
            .unwrap();
            let copy = w.cfg.current().clone();
            let _copy_cleanup = Cleanup(copy.id.clone());
            let events = activity.into_inner().unwrap();
            let files = events
                .iter()
                .filter(|event| event.phase == "copy")
                .collect::<Vec<_>>();
            let last = files.last().unwrap();
            assert_eq!(last.files, last.total_files);
            assert_eq!(last.bytes, last.total_bytes);
            assert!(files
                .windows(2)
                .all(|pair| pair[0].files <= pair[1].files && pair[0].bytes <= pair[1].bytes));
            assert!(files.iter().all(|e| !Path::new(&e.folder).is_absolute()));
            let dump = events.iter().rev().find(|e| e.phase == "export").unwrap();
            let load = events.iter().rev().find(|e| e.phase == "import").unwrap();
            assert_eq!(dump.database, "MySQL");
            assert!(
                dump.bytes > 0 && dump.bytes == load.total_bytes && load.bytes == load.total_bytes
            );
            eprintln!(
                "Copied {} files in {} progress updates and imported {} SQL bytes",
                last.files,
                files.len(),
                load.bytes
            );
            assert!(!w.targets(&copy.id).web);
            assert!(w.targets(&source.id).web);
            w.control(Action::Start, None, None).unwrap();
            let new = w.credentials(mysql).unwrap();
            assert_ne!(old.port, new.port);
            assert!(old.password != new.password && old.database != new.database);
            let file = if id == Wordpress {
                "wp-config.php"
            } else {
                "configuration.php"
            };
            let config = fs::read_to_string(Path::new(&copy.root).join(file)).unwrap();
            assert!(!config.contains(&old.password) && config.contains(&new.password));
            assert!(get(&copy, "/").contains("Local demo"));
            if id == Wordpress {
                check_wordpress_login(&copy, &password);
            } else {
                assert!(get(&copy, "/administrator/").contains("password"));
            }
            w.db_query(mysql, "CREATE TABLE clone_only (n INT)")
                .unwrap();
            w.select(source.id.clone()).unwrap();
            assert!(!w
                .db_tables(mysql)
                .unwrap()
                .iter()
                .any(|t| t == "clone_only"));
            w.stop_all().unwrap();
        }
    }
    #[test]
    #[ignore = "requires managed Apache and PHP"]
    fn real_php() {
        roundtrip(newest(Php))
    }
}
