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

#[derive(Clone, Copy, Serialize)]
struct Template {
    id: TemplateId,
    version: &'static str,
    size: u64,
    #[serde(skip)]
    url: &'static str,
    #[serde(skip)]
    hash: &'static str,
}

// Keep sources and verification data compiled together. Never execute code
// supplied by the webview or a remote catalog. Each pin has a real install test.
const BUILTINS:[Template;3]=[
    Template{id:Wordpress,version:"7.2",size:44133768,
        url:"https://downloads.wordpress.org/release/wordpress-7.2.zip",
        hash:"1c2cc8b25bf47aedc0bf5efcdd3188280cadab326ef40f2f90f84940517889a7"},
    Template{id:Joomla,version:"6.2.2",size:35460815,
        url:"https://github.com/joomla/joomla-cms/releases/download/6.2.2/Joomla_6.2.2-Stable-Full_Package.zip",
        hash:"1866010a481cd5c089ab14c839849dcc345427343f0b372ad402a92a23ef6263"},
    Template{id:Php,version:"",size:0,url:"",hash:""}
];

#[derive(Serialize)]
pub struct TemplateCatalog {
    parent: String,
    templates: [Template; 3],
}
pub fn template_catalog(home: &Path) -> TemplateCatalog {
    let sites = home.join("Sites");
    let parent = if sites.is_dir() { &sites } else { home };
    TemplateCatalog {
        parent: parent.to_string_lossy().into_owned(),
        templates: BUILTINS,
    }
}

// No Debug or Serialize on this type. The submitted password is used only
// during creation and never becomes part of project metadata or an event.
#[derive(Deserialize)]
pub struct CreateTemplate {
    pub template: TemplateId,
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
    fn template(self) -> Template {
        BUILTINS
            .into_iter()
            .find(|t| t.id == self)
            .expect("built-in template")
    }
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
        let folder = &self.folder;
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
fn reserve(parent: &Path, name: &str) -> Result<TempDir, String> {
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
    fn verified(&self, mut f: fs::File, notify: Notify<'_>) -> Result<Option<fs::File>, String> {
        report(notify, "verify", 0, self.size)?;
        if f.metadata().map_err(err)?.len() != self.size {
            return Ok(None);
        }
        let mut sha = Sha256::new();
        std::io::copy(&mut f, &mut sha).map_err(err)?;
        Ok((format!("{:x}", sha.finalize()) == self.hash).then_some(f))
    }
    fn archive(&self, home: &Path, notify: Notify<'_>) -> Result<fs::File, String> {
        let cache = self.archive_path(home);
        let folder = cache.parent().unwrap();
        private_dir(folder)?;
        if let Ok(file) = fs::File::open(&cache) {
            if let Some(verified) = self.verified(file, notify)? {
                return Ok(verified);
            }
        }
        let download = tempfile::NamedTempFile::new_in(folder)
            .map_err(err)?
            .into_temp_path();
        download_file(self.url, self.size, &download, |n| {
            report(notify, "download", n, self.size)
        })?;
        let file = self
            .verified(fs::File::open(&download).map_err(err)?, notify)?
            .ok_or("Template checksum or download size mismatch. No code was installed.")?;
        // Continue with the same verified file descriptor even if caching fails.
        let _ = download.persist(cache);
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

fn preflight(php: &str, ini: Option<&Path>, kind: TemplateId) -> Result<(), String> {
    let mut cmd = php_command(php, ini)?;
    let (check,need)=match kind{
        Joomla=>("PHP_VERSION_ID >= 80300 && extension_loaded('mysqli') && extension_loaded('mbstring') && extension_loaded('xml') && extension_loaded('SimpleXML') && extension_loaded('zlib')","Joomla requires PHP 8.3+ with MySQLi, mbstring, XML, SimpleXML and zlib."),
        Wordpress=>("PHP_VERSION_ID >= 70400 && extension_loaded('mysqli') && extension_loaded('json')","WordPress requires PHP 7.4+ with MySQLi and JSON."),
        Php=>return Ok(())
    };
    let out = cmd
        .arg("-r")
        .arg(format!("exit(({check}) ? 0 : 1);"))
        .output()
        .map_err(err)?;
    if !out.status.success() {
        return Err(need.into());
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
        "root":site.root,"url":site.address().trim_end_matches('/'),"title":site.name,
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
                    "Site setup was interrupted or timed out. Check PHP and MySQL settings.".into(),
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

    fn validate_destination(&self, request: &CreateTemplate) -> Result<PathBuf, String> {
        let parent = Path::new(&request.parent);
        if !parent.is_absolute() || !parent.is_dir() || request.parent.chars().any(char::is_control)
        {
            return Err("Choose an existing local parent folder.".into());
        }
        let base = fs::canonicalize(parent).map_err(err)?;
        let dest = base.join(&request.folder);
        let private = fs::canonicalize(&self.home).map_err(err)?;
        if dest.starts_with(&private) || private.starts_with(&dest) {
            return Err("Choose a folder outside LiteAMP’s private workspace.".into());
        }
        for p in self.cfg.projects.iter().chain(&self.cfg.archived) {
            let root = fs::canonicalize(&p.root).unwrap_or_else(|_| PathBuf::from(&p.root));
            if dest.starts_with(&root)
                || root.starts_with(&dest)
                || parent.join(&request.folder) == Path::new(&p.root)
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
        let parent = self.validate_destination(&request)?;
        let template = request.template.template();
        let cms = template.id != Php;
        let mut p = request.project.clone();
        p.id = Uuid::new_v4().simple().to_string();
        p.name = p.name.trim().to_owned();
        p.root = parent
            .join(&request.folder)
            .to_str()
            .ok_or("Choose a UTF-8 destination.")?
            .to_owned();
        p.host = p.host.trim().to_ascii_lowercase();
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
            ("MySQL", &settings.mysqld, cms),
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
                ("MySQL", settings.mysql_port, cms),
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
        preflight(&settings.php, ini.as_deref(), template.id)?;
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
        self.record(
            "LiteAMP",
            format!("{} project created.", template.id.name()),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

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
        let template = Joomla.template();
        let archive = root.path().join("fixture.zip");
        let notify = |_: TemplateProgress| true;
        fs::write(&archive, b"broken").unwrap();
        let same_length = Template {
            size: 6,
            ..template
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
        assert!(w.validate_destination(&r).is_err());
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
    fn roundtrip(id: TemplateId) {
        let (tmp, mut w, r) = fresh(id);
        let template = id.template();
        if let Some(dir) = std::env::var_os("LITEAMP_TEMPLATE_ARCHIVES") {
            if id != Php {
                let path = template.archive_path(&w.home);
                private_dir(path.parent().unwrap()).unwrap();
                let file = if id == Wordpress {
                    "wordpress.zip"
                } else {
                    "joomla.zip"
                };
                fs::copy(Path::new(&dir).join(file), &path).unwrap();
            }
        }
        let secret = r.password.clone();
        let parent = r.parent.clone();
        let mut phases = std::collections::BTreeSet::new();
        let observed = std::cell::RefCell::new(&mut phases);
        w.create_template(r, &|ev| {
            if observed.borrow_mut().insert(ev.phase) {
                eprintln!("{id:?} {}", ev.phase)
            }
            true
        })
        .unwrap();
        let p = w.cfg.current().clone();
        let _cleanup = Cleanup(p.id.clone());
        assert_eq!(p.template, Some(id));
        assert!(Path::new(&p.root).starts_with(tmp.path()));
        assert_eq!(p.mysql, id != Php);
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
        roundtrip(Wordpress)
    }
    #[test]
    #[ignore = "requires managed Apache, PHP and MySQL, downloads Joomla unless a test archive is supplied"]
    fn real_joomla() {
        roundtrip(Joomla)
    }
    #[test]
    #[ignore = "requires managed Apache and PHP"]
    fn real_php() {
        roundtrip(Php)
    }
}
