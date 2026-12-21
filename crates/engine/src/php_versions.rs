//! Inventory for the project PHP picker. Never run a binary just to label it.
use crate::{extensions::key, manager::known_version, Manager, PhpRuntime};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhpVersion {
    pub php: String,
    pub fpm: String,
    pub version: String,
    // Extension profiles belong to the CLI. Project pins also distinguish
    // genuinely different FPM binaries used with the same CLI.
    pub profile_id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<PhpRuntime>,
}

impl PhpVersion {
    pub(crate) fn matches(&self, php: &str, fpm: &str) -> bool {
        (self.php == php && self.fpm == fpm)
            || self.aliases.iter().any(|r| r.php == php && r.fpm == fpm)
    }
}

fn version_numbers(name: &str) -> Option<Vec<u32>> {
    let parts: Vec<_> = name
        .split('.')
        .map(|n| n.parse::<u32>().ok())
        .collect::<Option<_>>()?;
    (matches!(parts.len(), 2 | 3) && matches!((parts[0], parts[1]), (8, _) | (7, 0..=4) | (5, 6)))
        .then_some(parts)
}

// Check the actual DLL pairs, not a folder name. A directory containing
// multiple complete builds is ambiguous and unsafe for Apache to load.
#[cfg(windows)]
pub(crate) fn windows_php_major(dir: &Path) -> Option<u8> {
    let mut builds = [8, 7, 5].into_iter().filter(|major| {
        dir.join(format!("php{major}apache2_4.dll")).is_file()
            && dir.join(format!("php{major}ts.dll")).is_file()
    });
    let major = builds.next()?;
    builds.next().is_none().then_some(major)
}

#[cfg(windows)]
pub(crate) fn check_legacy_runtime(dir: &Path) -> Result<(), String> {
    // The archived 5.6 x64 build uses VC11. A missing runtime can raise
    // a blocking Windows loader dialog even during background CLI probes.
    if dir.join("php5ts.dll").is_file() {
        let system =
            std::env::var_os("SystemRoot").map(|p| std::path::PathBuf::from(p).join("System32"));
        let paths = std::env::var_os("PATH").unwrap_or_default();
        for dll in ["msvcr110.dll", "msvcp110.dll"] {
            if !std::iter::once(dir.to_owned())
                .chain(system.clone())
                .chain(std::env::split_paths(&paths))
                .any(|p| p.is_absolute() && p.join(dll).is_file())
            {
                return Err(format!("PHP 5.6 needs {dll}. Install Microsoft's Visual C++ 2012 Update 4 Redistributable (x64), then try again."));
            }
        }
    }
    Ok(())
}

pub(crate) fn php_version(php: &str) -> String {
    fn label(candidate: &Path) -> Option<String> {
        if let Some(version) = candidate
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("php"))
            .filter(|v| version_numbers(v).is_some())
        {
            return Some(version.to_string());
        }
        let label = known_version(&candidate.to_string_lossy());
        version_numbers(&label).map(|_| label)
    }
    let path = Path::new(php);
    label(path)
        .or_else(|| path.canonicalize().ok().as_deref().and_then(label))
        .unwrap_or_else(|| "—".into())
}

impl Manager {
    pub fn php_versions(&self) -> Vec<PhpVersion> {
        let mut versions: Vec<PhpVersion> = vec![];
        let mut add = |cli: &Path, fpm: &Path| {
            let php = cli.to_string_lossy();
            let server = fpm.to_string_lossy();
            if !cli.is_absolute()
                || versions.iter().any(|v| v.matches(&php, &server))
                || !cli.is_file()
                || (cfg!(unix) && (!fpm.is_absolute() || !fpm.is_file()))
            {
                return;
            }
            let profile_id = key(&php);
            let php = php.into_owned();
            let fpm = server.into_owned();
            if let Some(version) = versions.iter_mut().find(|v| {
                v.profile_id == profile_id
                    && (cfg!(windows) || v.fpm == fpm || key(&v.fpm) == key(&fpm))
            }) {
                // Keep the original pin addressable without changing project files.
                version.aliases.push(PhpRuntime { php, fpm });
                return;
            }
            versions.push(PhpVersion {
                version: php_version(&php),
                php,
                fpm,
                profile_id,
                aliases: Vec::new(),
            });
        };
        let s = &self.cfg.settings;
        add(Path::new(&s.php), Path::new(&s.fpm));
        for pin in self
            .cfg
            .projects
            .iter()
            .filter_map(|p| p.php_runtime.as_ref())
        {
            add(Path::new(&pin.php), Path::new(&pin.fpm));
        }
        #[cfg(windows)]
        for dir in std::fs::read_dir(self.home.join("runtimes/php"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if dir.file_type().is_ok_and(|kind| kind.is_dir())
                && version_numbers(&dir.file_name().to_string_lossy())
                    .is_some_and(|parts| windows_php_major(&dir.path()) == Some(parts[0] as u8))
            {
                add(&dir.path().join("php.exe"), Path::new(""));
            }
        }
        #[cfg(unix)]
        {
            // Limit discovery to conventional installation paths, never the system PATH.
            for prefix in ["/usr", "/usr/local", "/opt/homebrew"] {
                let base = Path::new(prefix);
                for (major, minor) in (0..=10)
                    .map(|n| (8, n))
                    .chain((0..=4).map(|n| (7, n)))
                    .chain([(5, 6)])
                {
                    let v = format!("{major}.{minor}");
                    add(
                        &base.join(format!("bin/php{v}")),
                        &base.join(format!("sbin/php-fpm{v}")),
                    );
                    if prefix != "/usr" {
                        let opt = base.join(format!("opt/php@{v}"));
                        add(&opt.join("bin/php"), &opt.join("sbin/php-fpm"));
                    }
                }
                let opt = base.join("opt/php");
                add(&opt.join("bin/php"), &opt.join("sbin/php-fpm"));
            }
        }
        versions.sort_by_cached_key(|v| std::cmp::Reverse(version_numbers(&v.version)));
        versions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn version_labels_do_not_require_running_php() {
        assert_eq!(php_version("/usr/bin/php8.3"), "8.3");
        assert_eq!(php_version("/opt/homebrew/opt/php@8.4/bin/php"), "8.4");
        assert_eq!(php_version("/runtimes/php/8.5.1/php.exe"), "8.5.1");
        assert_eq!(php_version("/runtimes/php/5.6.40/php.exe"), "5.6.40");
        assert_eq!(php_version("/usr/bin/php7.4"), "7.4");
        assert_eq!(php_version("/opt/homebrew/opt/php@5.6/bin/php"), "5.6");
        assert!(version_numbers("7.4.33") > version_numbers("5.6.40"));
        assert!(version_numbers("7.5").is_none());
        assert!(version_numbers("5.5.38").is_none());
        assert_eq!(php_version("/custom/php"), "—");
        assert!(version_numbers("8.10.0") > version_numbers("8.9.9"));
        assert!(version_numbers("8.5.1RC1").is_none());
    }

    #[test]
    #[cfg(windows)]
    fn discovery_requires_a_matching_unambiguous_apache_pair() {
        let temp = tempfile::tempdir().unwrap();
        let manager = Manager::open(temp.path().to_owned()).unwrap();
        let dir = temp.path().join("runtimes/php/7.4.33");
        fs::create_dir_all(&dir).unwrap();
        let php = dir.join("php.exe");
        fs::write(&php, []).unwrap();
        let found = || {
            manager
                .php_versions()
                .iter()
                .any(|p| Path::new(&p.php) == php)
        };
        fs::write(dir.join("php5ts.dll"), []).unwrap();
        fs::write(dir.join("php7apache2_4.dll"), []).unwrap();
        assert!(!found());
        fs::write(dir.join("php7ts.dll"), []).unwrap();
        assert!(found());
        fs::write(dir.join("php5apache2_4.dll"), []).unwrap();
        assert!(!found());
        fs::remove_file(dir.join("php7ts.dll")).unwrap();
        assert!(!found());
    }

    #[test]
    fn aliases_resolve_to_one_extension_profile_and_keep_original_pins_usable() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut manager = Manager::open(root.to_path_buf()).unwrap();
        let php = root.join("php.exe");
        fs::write(&php, []).unwrap();
        let alias = root.join(if cfg!(windows) {
            "PHP.exe"
        } else {
            "linked-php"
        });
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&php, &alias).unwrap();
            let fpm = root.join("php-fpm");
            fs::write(&fpm, []).unwrap();
            manager.cfg.settings.fpm = fpm.to_string_lossy().into_owned();
        }
        #[cfg(windows)]
        manager.cfg.settings.fpm.clear();
        manager.cfg.settings.php = php.to_string_lossy().into_owned();
        let pin = PhpRuntime {
            php: alias.to_string_lossy().into_owned(),
            fpm: manager.cfg.settings.fpm.clone(),
        };
        manager.cfg.projects[0].php_runtime = Some(pin.clone());
        let builds = manager.php_versions();
        let same: Vec<_> = builds
            .iter()
            .filter(|v| v.profile_id == key(&pin.php))
            .collect();
        assert_eq!(same.len(), 1);
        assert!(same[0].matches(&pin.php, &pin.fpm));
        assert!(same[0].matches(&manager.cfg.settings.php, &pin.fpm));
        assert_eq!(same[0].aliases.as_slice(), std::slice::from_ref(&pin));
        let json = serde_json::to_value(same[0]).unwrap();
        assert_eq!(json["profileId"], key(&pin.php));
        assert_eq!(json["aliases"][0]["php"], pin.php);

        let other = root.join("second-php.exe");
        fs::write(&other, []).unwrap();
        manager.cfg.settings.php = other.to_string_lossy().into_owned();
        let separate = manager.php_versions();
        let distinct = separate
            .iter()
            .find(|v| v.php == manager.cfg.settings.php)
            .unwrap();
        assert_ne!(distinct.profile_id, same[0].profile_id);
        assert!(!distinct.matches(&pin.php, &pin.fpm));
    }

    #[cfg(unix)]
    #[test]
    fn cli_with_distinct_fpm_installations_keeps_both_project_choices() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut manager = Manager::open(root.to_path_buf()).unwrap();
        for name in ["php", "php-fpm-a", "php-fpm-b"] {
            fs::write(root.join(name), []).unwrap();
        }
        let php = root.join("php").to_string_lossy().into_owned();
        manager.cfg.settings.php = php.clone();
        manager.cfg.settings.fpm = root.join("php-fpm-a").to_string_lossy().into_owned();
        manager.cfg.projects[0].php_runtime = Some(PhpRuntime {
            php: php.clone(),
            fpm: root.join("php-fpm-b").to_string_lossy().into_owned(),
        });
        let versions = manager.php_versions();
        let builds: Vec<_> = versions.iter().filter(|v| v.php == php).collect();
        assert_eq!(builds.len(), 2);
        assert_ne!(builds[0].fpm, builds[1].fpm);
        assert_eq!(builds[0].profile_id, builds[1].profile_id);
    }

    #[test]
    fn includes_pins_and_default_once_and_ignores_missing_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let mut manager = Manager::open(home.to_owned()).unwrap();
        let cli = home.join("php8.5");
        let fpm = home.join("php-fpm8.5");
        fs::write(&cli, b"").unwrap();
        fs::write(&fpm, b"").unwrap();
        let php = cli.to_string_lossy().into_owned();
        let fpm = if cfg!(unix) {
            fpm.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        manager.cfg.settings.php = php.clone();
        manager.cfg.settings.fpm = fpm.clone();
        manager.cfg.projects[0].php_runtime = Some(crate::config::PhpRuntime {
            php: php.clone(),
            fpm,
        });
        let count = |manager: &Manager| {
            manager
                .php_versions()
                .iter()
                .filter(|v| v.php == php)
                .count()
        };
        assert_eq!(count(&manager), 1);
        manager.cfg.settings.php.clear();
        assert_eq!(count(&manager), 1);
        fs::remove_file(cli).unwrap();
        assert_eq!(count(&manager), 0);
    }
}
