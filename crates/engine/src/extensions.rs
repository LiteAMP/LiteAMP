//! PHP modules are local to an installed executable. Only inventory requests
//! probe an unconfigured Windows build. Ordinary snapshots never launch PHP.
use crate::{config::Config, web, xdebug, Settings};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(any(unix, test))]
mod unix;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DebugStart {
    #[default]
    Trigger,
    Yes,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct XdebugOptions {
    pub enabled: bool,
    pub port: u16,
    pub start: DebugStart,
    pub path: Option<String>,
}

impl Default for XdebugOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 9003,
            start: DebugStart::Trigger,
            path: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct Profile {
    enabled: BTreeSet<String>,
    pub(crate) xdebug: XdebugOptions,
    branch: String,
    build: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhpExtension {
    pub name: String,
    pub built_in: bool,
    pub enabled: bool,
    pub default_enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhpExtensions {
    pub version: String,
    pub extension_dir: String,
    pub extensions: Vec<PhpExtension>,
    pub xdebug: XdebugOptions,
    pub xdebug_path: Option<String>,
    pub xdebug_available: Option<&'static str>,
    pub sites: Vec<String>,
    pub running_sites: Vec<String>,
}

#[derive(Default, Deserialize)]
struct Probe {
    version: String,
    branch: String,
    build: String,
    x64: bool,
    #[cfg(any(unix, test))]
    extension_dir: String,
    loaded: Vec<String>,
    #[cfg(any(unix, test))]
    ini: Vec<String>,
    debugger: String,
}

struct Inventory {
    base: String,
    modules: Vec<Module>,
    xdebug: Option<PathBuf>,
}

struct Module {
    name: String,
    path: PathBuf,
    default_enabled: bool,
    zend: bool,
}

pub(crate) struct Plan {
    pub(crate) ini: String,
    pub(crate) required: BTreeSet<String>,
}

pub(crate) fn key(php: &str) -> String {
    let path = Path::new(php).canonicalize().unwrap_or_else(|_| php.into());
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    return raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_lowercase();
    #[cfg(unix)]
    raw.into_owned()
}

pub(crate) fn isolated(cmd: &mut Command) -> &mut Command {
    cmd.env_remove("PHPRC")
        .env_remove("PHP_INI_SCAN_DIR")
        .env_remove("XDEBUG_MODE")
        .env_remove("XDEBUG_CONFIG")
        .env_remove("XDEBUG_SESSION")
        .env_remove("XDEBUG_TRIGGER")
}

const PROBE: &str = r#"
$info='';
if (function_exists('phpinfo')) {
    ob_start(); phpinfo(INFO_GENERAL); $info=ob_get_clean();
}
preg_match('/^Zend Extension Build => ([^\r\n]+)/m',$info,$build);
$ini=php_ini_loaded_file();
$scanned=php_ini_scanned_files();
$data=[
    'version'=>PHP_VERSION,
    'branch'=>PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION,
    'build'=>trim(isset($build[1])?$build[1]:''),
    'x64'=>PHP_INT_SIZE===8 && preg_match('/^Architecture => x64\s*$/mi',$info)===1,
    'extension_dir'=>ini_get('extension_dir'),
    'loaded'=>get_loaded_extensions(),
    'ini'=>array_merge($ini?[$ini]:[], $scanned?preg_split('/,\s*/',trim($scanned)):[]),
    'debugger'=>phpversion('xdebug')?:''
];
if (function_exists('json_encode')) {
    echo json_encode($data);
} else {
    // On some Unix PHP 5/7 packages JSON is itself an optional extension.
    // A clean -n probe must work even when json.so isn't loaded.
    function field($v) {
        if (is_bool($v)) return $v?'true':'false';
        if (is_array($v)) return '['.implode(',',array_map('field',$v)).']';
        return '"'.addcslashes($v,"\\\"\n\r\t").'"';
    }
    $fields=[];
    foreach ($data as $k=>$v) $fields[]=field($k).':'.field($v);
    echo '{'.implode(',',$fields).'}';
}"#;

enum Source<'a> {
    Clean,
    #[cfg(unix)]
    System,
    Generated(&'a Path),
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn probe(php: &Path, source: Source<'_>) -> Result<Probe, String> {
    let mut cmd = Command::new(php);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        crate::php_versions::check_legacy_runtime(php.parent().ok_or("Invalid PHP location.")?)?;
        cmd.creation_flags(0x08000000);
    }
    let mut output = tempfile::tempfile().map_err(err)?;
    isolated(&mut cmd)
        .current_dir(php.parent().ok_or("Invalid PHP location.")?)
        .env("XDEBUG_MODE", "off")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(output.try_clone().map_err(err)?);
    match source {
        Source::Clean => {
            cmd.arg("-n");
        }
        #[cfg(unix)]
        Source::System => {}
        Source::Generated(file) => {
            cmd.env("PHP_INI_SCAN_DIR", "").arg("-c").arg(file);
        }
    }
    // A broken native module must not hang the desktop or expose phpinfo.
    let mut child = cmd
        .args([
            "-d",
            "display_errors=0",
            "-d",
            "display_startup_errors=0",
            "-d",
            "log_errors=0",
            "-d",
            "auto_prepend_file=",
            "-d",
            "auto_append_file=",
            "-r",
            PROBE,
        ])
        .spawn()
        .map_err(|e| format!("Cannot inspect this PHP executable. {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(status) = child.try_wait().map_err(err)? {
            if !status.success() {
                return Err("PHP could not load this configuration. Check the module version and dependencies.".into());
            }
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("PHP took too long to report its extensions.".into());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    output.rewind().map_err(err)?;
    serde_json::from_reader(output.take(1024 * 1024)).map_err(|_| {
        "PHP did not return a valid extension list. Check the executable and its startup settings.".into()
    })
}

pub(crate) fn normalized(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "zend opcache" => "opcache".into(),
        other => other.to_owned(),
    }
}

/// Inspect the same private ini that Composer will inherit, without ever
/// starting Composer or executing a project's plugins during discovery.
pub(crate) fn cli_info(
    php: &Path,
    ini: Option<&Path>,
) -> Result<(String, BTreeSet<String>), String> {
    let source = match ini {
        Some(file) => Source::Generated(file),
        #[cfg(unix)]
        None => Source::System,
        #[cfg(windows)]
        None => Source::Clean,
    };
    let info = probe(php, source)?;
    Ok((
        info.version,
        info.loaded.iter().map(|s| normalized(s)).collect(),
    ))
}

#[cfg(windows)]
pub(crate) const DEFAULTS: &[&str] = &[
    "curl",
    "fileinfo",
    "gd",
    "intl",
    "mbstring",
    "mysqli",
    "openssl",
    "pdo_mysql",
    "pdo_pgsql",
    "pdo_sqlite",
    "pgsql",
    "sodium",
    "sqlite3",
    "zip",
];

#[cfg(windows)]
fn windows_inventory(php: &Path) -> Result<Inventory, String> {
    let dir = php.parent().ok_or("Invalid PHP location.")?.join("ext");
    let mut modules = Vec::new();
    let mut xdebug = None;
    if dir.is_dir() {
        for file in std::fs::read_dir(&dir).map_err(err)? {
            let file = file.map_err(err)?;
            if !file.file_type().map_err(err)?.is_file() {
                continue;
            }
            let filename = file.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(name) = filename
                .strip_prefix("php_")
                .and_then(|s| s.strip_suffix(".dll"))
            else {
                continue;
            };
            if name == "xdebug" {
                xdebug = Some(file.path());
                continue;
            }
            // GD reports itself as "gd" even when the PHP 5/7 DLL was gd2.
            let name = match name {
                "gd2" if dir.join("php_gd.dll").is_file() => continue,
                "gd2" => "gd",
                other => other,
            };
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || matches!(name, "dl_test" | "zend_test" | "phpdbg" | "xdebug")
            {
                continue;
            }
            modules.push(Module {
                name: name.into(),
                path: file.path(),
                default_enabled: DEFAULTS.contains(&name),
                zend: name == "opcache",
            });
        }
    }
    // mbstring must precede exif on Windows. Keep all other modules stable.
    modules.sort_by(|a, b| (a.name != "mbstring", &a.name).cmp(&(b.name != "mbstring", &b.name)));
    Ok(Inventory {
        base: format!("extension_dir=\"{}\"\n", web::path(&dir)?),
        modules,
        xdebug,
    })
}

pub(crate) struct Inspection {
    clean: Probe,
    inventory: Inventory,
    dir: String,
}

impl Inspection {
    pub(crate) fn new(php: &Path) -> Result<Self, String> {
        let clean = probe(php, Source::Clean)?;
        #[cfg(windows)]
        let (inventory, dir) = (
            windows_inventory(php)?,
            php.parent()
                .ok_or("Invalid PHP location.")?
                .join("ext")
                .to_string_lossy()
                .into_owned(),
        );
        #[cfg(unix)]
        let (inventory, dir) = {
            let normal = probe(php, Source::System)?;
            (unix::discover(&clean, &normal)?, normal.extension_dir)
        };
        Ok(Self {
            clean,
            inventory,
            dir,
        })
    }

    fn build(&self) -> &str {
        if self.clean.x64 {
            &self.clean.build
        } else {
            ""
        }
    }

    pub(crate) fn install(&self, home: &Path) -> Result<(), String> {
        xdebug::install(home, &self.clean.branch, self.build())
    }

    fn builtins(&self) -> BTreeSet<String> {
        self.clean
            .loaded
            .iter()
            .map(|n| normalized(n))
            .filter(|name| name != "opcache" && name != "xdebug")
            .collect()
    }

    pub(crate) fn describe(
        &self,
        home: &Path,
        profile: Option<&Profile>,
        sites: Vec<String>,
        running_sites: Vec<String>,
    ) -> PhpExtensions {
        let builtin = self.builtins();
        let mut extensions: Vec<_> = self
            .inventory
            .modules
            .iter()
            .filter(|m| m.name != "opcache" && !builtin.contains(&m.name))
            .map(|m| PhpExtension {
                name: m.name.clone(),
                built_in: false,
                default_enabled: m.default_enabled,
                enabled: profile.map_or(m.default_enabled, |p| p.enabled.contains(&m.name)),
            })
            .collect();
        extensions.extend(builtin.into_iter().map(|name| PhpExtension {
            name,
            built_in: true,
            enabled: true,
            default_enabled: true,
        }));
        extensions.sort_by(|a, b| a.name.cmp(&b.name));
        let detected = xdebug::path(home, &self.clean.branch, self.build())
            .or_else(|| self.inventory.xdebug.clone());
        PhpExtensions {
            version: self.clean.version.clone(),
            extension_dir: self.dir.clone(),
            extensions,
            xdebug: profile.map(|p| p.xdebug.clone()).unwrap_or_default(),
            xdebug_path: detected.map(|p| p.to_string_lossy().into_owned()),
            xdebug_available: xdebug::available(&self.clean.branch, self.build()),
            sites,
            running_sites,
        }
    }

    pub(crate) fn validate(
        &self,
        home: &Path,
        php: &Path,
        enabled: Vec<String>,
        xdebug: XdebugOptions,
        opcache: bool,
    ) -> Result<Profile, String> {
        let builtin = self.builtins();
        let enabled = enabled
            .into_iter()
            .filter(|name| !builtin.contains(name))
            .collect();
        let profile = Profile {
            enabled,
            xdebug,
            branch: self.clean.branch.clone(),
            build: self.build().to_owned(),
        };
        let plan = self.inventory.render(home, &profile, opcache)?;
        let temp = tempfile::Builder::new()
            .prefix("php-check-")
            .tempdir_in(home)
            .map_err(err)?;
        let ini = plan.write(temp.path())?;
        let result = probe(php, Source::Generated(&ini))?;
        let actual: BTreeSet<_> = result.loaded.iter().map(|name| normalized(name)).collect();
        let missing: Vec<_> = plan.required.difference(&actual).cloned().collect();
        if !missing.is_empty() {
            return Err(format!(
                "PHP {} could not load {}. Check the extension build and its dependencies. No sites were restarted.",
                self.clean.version,
                missing.join(", ")
            ));
        }
        if profile.xdebug.enabled && !result.debugger.starts_with("3.") {
            return Err("Choose a compatible Xdebug 3 module for this PHP build.".into());
        }
        Ok(profile)
    }
}

impl Inventory {
    fn render(&self, home: &Path, profile: &Profile, opcache: bool) -> Result<Plan, String> {
        if profile.xdebug.port < 1024 {
            return Err("Choose an IDE port between 1024 and 65535.".into());
        }
        let mut ini = self.base.clone();
        let mut required = BTreeSet::new();
        for m in &self.modules {
            if m.name == "opcache" {
                if !opcache {
                    continue;
                }
            } else if !profile.enabled.contains(&m.name) {
                continue;
            }
            if !m.path.is_file() {
                return Err(format!(
                    "The {} module is missing. Review PHP extensions.",
                    m.name
                ));
            }
            let directive = if m.zend {
                "zend_extension"
            } else {
                "extension"
            };
            ini.push_str(&format!("{directive}=\"{}\"\n", web::path(&m.path)?));
            if m.name != "opcache" {
                required.insert(m.name.clone());
            }
        }
        if let Some(name) = profile.enabled.difference(&required).next() {
            return Err(format!(
                "The {name} extension is unavailable for this PHP build. Review PHP extensions."
            ));
        }
        // Xdebug is a Zend extension and must come after OPcache.
        let debug = &profile.xdebug;
        if debug.enabled {
            let binary = debug
                .path
                .as_ref()
                .map(PathBuf::from)
                .or_else(|| xdebug::path(home, &profile.branch, &profile.build))
                .or_else(|| self.xdebug.clone())
                .ok_or("Install Xdebug or select a compatible module first.")?;
            let suffix = if cfg!(windows) { "dll" } else { "so" };
            if !binary.is_absolute()
                || !binary.is_file()
                || !binary
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(suffix))
            {
                return Err(format!("Select an installed Xdebug .{suffix} file."));
            }
            let start = match debug.start {
                DebugStart::Trigger => "trigger",
                DebugStart::Yes => "yes",
            };
            ini.push_str(&format!(
                "zend_extension=\"{}\"\nxdebug.mode=debug\nxdebug.start_with_request={start}\nxdebug.client_host=127.0.0.1\nxdebug.client_port={}\nxdebug.discover_client_host=0\nxdebug.connect_timeout_ms=200\n",
                web::path(&binary)?,
                debug.port
            ));
            required.insert("xdebug".into());
        }
        Ok(Plan { ini, required })
    }
}

impl Plan {
    pub(crate) fn write(&self, dir: &Path) -> Result<PathBuf, String> {
        crate::config::private_dir(dir)?;
        let file = dir.join("php.ini");
        crate::write_atomic(&file, self.ini.as_bytes())?;
        Ok(file)
    }
}

impl Config {
    pub(crate) fn extension_profile(&self, s: &Settings) -> Option<&Profile> {
        if self.php_extensions.is_empty() {
            return None;
        }
        self.php_extensions.get(&key(&s.php))
    }
    pub(crate) fn extension_plan(&self, home: &Path, s: &Settings) -> Result<Option<Plan>, String> {
        self.extension_profile(s)
            .map(|p| p.plan(home, s))
            .transpose()
    }
}

impl Profile {
    pub(crate) fn plan(&self, home: &Path, s: &Settings) -> Result<Plan, String> {
        let php = Path::new(&s.php);
        #[cfg(windows)]
        let inventory = windows_inventory(php)?;
        #[cfg(unix)]
        let inventory = Inspection::new(php)?.inventory;
        inventory.render(home, self, s.php_options.opcache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn profile() -> Profile {
        Profile {
            enabled: BTreeSet::from(["soap".to_owned()]),
            xdebug: XdebugOptions::default(),
            branch: "8.5".into(),
            build: String::new(),
        }
    }

    fn inventory(home: &Path) -> Inventory {
        let module = |name: &str| {
            let path = home
                .join(name)
                .with_extension(if cfg!(windows) { "dll" } else { "so" });
            fs::write(&path, []).unwrap();
            Module {
                name: name.into(),
                path,
                default_enabled: name == "gd",
                zend: name == "opcache",
            }
        };
        Inventory {
            base: String::new(),
            modules: vec![module("gd"), module("soap"), module("opcache")],
            xdebug: Some(module("xdebug").path),
        }
    }

    #[test]
    fn xdebug_is_opt_in_local_and_loaded_after_opcache() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let modules = inventory(home);
        let mut prefs = profile();
        let plain = modules.render(home, &prefs, false).unwrap();
        assert_eq!(plain.required, prefs.enabled);
        assert_eq!(plain.ini.lines().count(), 1);
        assert!(plain.ini.contains("soap."));
        prefs.xdebug.enabled = true;
        let debug = modules.render(home, &prefs, true).unwrap();
        assert!(debug.ini.find("opcache.").unwrap() < debug.ini.find("xdebug.").unwrap());
        assert_eq!(debug.ini.matches("zend_extension=").count(), 2);
        assert!(debug.ini.contains("xdebug.start_with_request=trigger\n"));
        assert!(debug.ini.contains("xdebug.client_host=127.0.0.1\n"));
        assert!(debug.ini.contains("xdebug.client_port=9003\n"));
        assert!(debug.ini.contains("xdebug.discover_client_host=0\n"));
        assert!(debug.required.contains("xdebug"));
    }

    #[test]
    fn rejects_unlisted_and_missing_modules_and_invalid_debug_options() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let modules = inventory(home);
        let check = |prefs: &Profile| modules.render(home, prefs, false).is_err();
        let mut prefs = profile();
        prefs.enabled.insert("../unlisted".into());
        assert!(check(&prefs));
        prefs = profile();
        prefs.xdebug.enabled = true;
        prefs.xdebug.port = 80;
        assert!(check(&prefs));
        prefs.xdebug.port = 9003;
        prefs.xdebug.path = Some("relative.dll".into());
        assert!(check(&prefs));
        fs::remove_file(&modules.modules[1].path).unwrap();
        assert!(check(&profile()));
    }

    #[test]
    fn builtins_are_read_only_and_overrides_keep_the_original_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let inspection = Inspection {
            clean: Probe {
                loaded: vec!["JSON".into(), "Zend OPcache".into()],
                ..Default::default()
            },
            inventory: inventory(home),
            dir: String::new(),
        };
        let info = inspection.describe(home, Some(&profile()), vec![], vec![]);
        let rows: Vec<_> = info
            .extensions
            .iter()
            .map(|e| (e.name.as_str(), e.built_in, e.enabled, e.default_enabled))
            .collect();
        assert_eq!(
            rows,
            [
                ("gd", false, false, true),
                ("json", true, true, true),
                ("soap", false, true, false)
            ]
        );
    }

    #[test]
    fn legacy_workspaces_and_unrelated_executables_need_no_override_or_probe() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let original = Config::load(home).unwrap();
        let legacy = serde_json::to_value(original).unwrap();
        assert!(legacy.get("phpExtensions").is_none());
        let mut cfg: Config = serde_json::from_value(legacy).unwrap();
        cfg.php_extensions.insert(key("other-php"), profile());
        cfg.settings.php = "unconfigured-php".into();
        assert!(cfg.extension_plan(home, &cfg.settings).unwrap().is_none());
        cfg.persist(home).unwrap();
        assert_eq!(
            Config::load(home).unwrap().php_extensions,
            cfg.php_extensions
        );
    }

    #[cfg(windows)]
    #[test]
    fn legacy_gd_name_matches_its_php_module_and_uses_the_actual_dll() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("ext");
        fs::create_dir(&dir).unwrap();
        let php = temp.path().join("php.exe");
        for dll in ["php_gd2.dll", "php_gd.dll"] {
            fs::write(dir.join(dll), []).unwrap();
            let inv = windows_inventory(&php).unwrap();
            assert_eq!(inv.modules.len(), 1);
            assert_eq!(inv.modules[0].name, "gd");
            assert!(inv.modules[0].default_enabled);
            assert_eq!(inv.modules[0].path, dir.join(dll));
            assert_eq!(web::extension_ini(&dir), format!("extension={dll}\n"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_only_lists_php_modules_and_orders_mbstring_before_exif() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("ext");
        fs::create_dir(&dir).unwrap();
        for file in [
            "php_gd.dll",
            "php_exif.dll",
            "php_mbstring.dll",
            "php_xdebug.dll",
            "php_dl_test.dll",
            "php_zend_test.dll",
            "unrelated.dll",
        ] {
            fs::write(dir.join(file), []).unwrap();
        }
        let inv = windows_inventory(&temp.path().join("php.exe")).unwrap();
        assert!(inv.xdebug.is_some());
        let modules: Vec<_> = inv
            .modules
            .iter()
            .map(|m| (m.name.as_str(), m.default_enabled))
            .collect();
        assert_eq!(modules, [("mbstring", true), ("exif", false), ("gd", true)]);
    }
}
