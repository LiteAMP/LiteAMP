//! Build a private PHP configuration from the selected CLI's actual INI
//! sequence. Never edit a distribution's php.ini, conf.d or PECL files.

use super::{normalized, Inventory, Module, Probe};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

fn local(path: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some_and(|s| {
            !s.starts_with("//")
                && !s.starts_with(r"\\")
                && !s.contains(['"', '$'])
                && !s.chars().any(char::is_control)
        })
}

// Common INI forms are extension=pdo, extension="pdo.so" or an absolute
// library path. Never look in the project directory or a relative path.
fn library(value: &str, dir: &Path) -> Option<PathBuf> {
    let value = value.trim_start();
    let name = match value.chars().next()? {
        quote @ ('\'' | '"') => {
            let (name, rest) = value[1..].split_once(quote)?;
            if !rest.trim().is_empty() && !rest.trim_start().starts_with(';') {
                return None;
            }
            name
        }
        _ => value.split(';').next()?.trim_end(),
    };
    let path = Path::new(name);
    if local(path) {
        return Some(path.to_owned());
    }
    if !local(dir) || name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return None;
    }
    let path = dir.join(name);
    Some(if path.extension().is_some() {
        path
    } else {
        path.with_extension("so")
    })
}

pub(super) fn discover(clean: &Probe, normal: &Probe) -> Result<Inventory, String> {
    let mut result = Inventory {
        base: String::new(),
        modules: Vec::new(),
        xdebug: None,
    };
    let mut seen: HashSet<_> = clean.loaded.iter().map(|s| normalized(s)).collect();
    let loaded: HashSet<_> = normal.loaded.iter().map(|s| normalized(s)).collect();
    let dir = [normal.extension_dir.as_str(), clean.extension_dir.as_str()]
        .into_iter()
        .map(Path::new)
        .find(|path| local(path))
        .unwrap_or(Path::new(""));

    let mut add = |path: PathBuf, zend: bool| {
        if !local(&path) || path.extension().is_none_or(|suffix| suffix != "so") || !path.is_file()
        {
            return;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            return;
        };
        let name = stem.to_ascii_lowercase();
        if name == "xdebug" || name.starts_with("xdebug-") {
            // The parent loads Xdebug last and only on explicit opt-in.
            result.xdebug.get_or_insert(path);
            return;
        }
        if matches!(name.as_str(), "dl_test" | "zend_test" | "phpdbg")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || !seen.insert(name.clone())
        {
            return;
        }
        result.modules.push(Module {
            default_enabled: loaded.contains(&name),
            zend: zend || name == "opcache",
            name,
            path,
        });
    };

    // PHP's scan order matters, e.g. Debian loads mysqlnd before mysqli and
    // PDO before its drivers. Keep the probe's order instead of sorting names.
    for file in &normal.ini {
        let path = Path::new(file);
        if !local(path) || !path.is_file() {
            return Err(format!("Cannot read the PHP configuration at {file}."));
        }
        let ini = fs::read_to_string(path)
            .map_err(|e| format!("Could not read the PHP configuration at {file}. {e}"))?;
        // [HOST=...] and [PATH=...] belong to the original server. PHP can
        // retain their active config table even after another [PHP] header,
        // diverting later settings away from the managed instance.
        let mut scoped = false;
        for line in ini.trim_start_matches('\u{feff}').lines() {
            let text = line.trim_start();
            if text.is_empty() || text.starts_with(';') {
                continue;
            }
            if let Some(section) = text.strip_prefix('[') {
                let header = section.trim_start().to_ascii_lowercase();
                scoped = header.starts_with("path") || header.starts_with("host");
            }
            if scoped {
                continue;
            }
            if let Some((key, value)) = text.split_once('=') {
                let key = key.trim_end().to_ascii_lowercase();
                if matches!(key.as_str(), "extension" | "zend_extension") {
                    if let Some(path) = library(value, dir) {
                        add(path, key == "zend_extension");
                    }
                    continue;
                }
                if key.starts_with("xdebug.") {
                    continue;
                }
            }
            result.base.push_str(line);
            result.base.push('\n');
        }
    }
    // The parent follows this with the selected modules and Xdebug options.
    result.base.push_str("[PHP]\n");
    if local(dir) && dir.is_dir() {
        let entries = fs::read_dir(dir)
            .map_err(|e| format!("Could not list extensions in {}. {e}", dir.display()))?;
        let mut paths = entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                format!(
                    "Could not read an extension entry in {}. {e}",
                    dir.display()
                )
            })?;
        paths.sort();
        for path in paths {
            add(path, false);
        }
    }
    // For modules without an active INI entry, put common dependencies
    // before their consumers when enabling both together. Preserve the
    // original order of every module that already loaded successfully.
    result.modules.sort_by_key(|module| {
        if module.default_enabled {
            0
        } else if matches!(
            module.name.as_str(),
            "mysqlnd" | "pdo" | "xml" | "mbstring" | "igbinary" | "msgpack"
        ) {
            1
        } else {
            2
        }
    });
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn preserves_debian_ini_order_and_discovers_inactive_extensions() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for name in [
            "pdo",
            "pdo_mysql",
            "mysqlnd",
            "mysqli",
            "zip",
            "opcache",
            "xdebug",
            "json",
        ] {
            fs::write(dir.join(format!("{name}.so")), []).unwrap();
        }
        let files = [
            ("php.ini", "[Date]\ndate.timezone=UTC\n;extension=zip\n"),
            ("10-opcache.ini", "zend_extension = opcache.so\n"),
            ("10-pdo.ini", "extension = 'pdo' ; first\n"),
            ("10-mysqlnd.ini", "extension=mysqlnd.so\n"),
            (
                "20-drivers.ini",
                "extension=\"pdo_mysql.so\"\nextension=mysqli.so\nextension=pdo.so\n",
            ),
            (
                "20-xdebug.ini",
                "zend_extension=xdebug\nxdebug.client_host=example.test\n",
            ),
        ];
        let clean = Probe {
            loaded: vec!["json".into()],
            ..Default::default()
        };
        let normal = Probe {
            extension_dir: dir.to_str().unwrap().into(),
            ini: files
                .iter()
                .map(|(name, text)| {
                    let path = dir.join(name);
                    fs::write(&path, text).unwrap();
                    path.to_str().unwrap().to_string()
                })
                .collect(),
            loaded: [
                "json",
                "Zend OPcache",
                "PDO",
                "mysqlnd",
                "pdo_mysql",
                "mysqli",
                "xdebug",
            ]
            .map(String::from)
            .to_vec(),
            ..Default::default()
        };
        let result = discover(&clean, &normal).unwrap();
        assert_eq!(
            result
                .modules
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            ["opcache", "pdo", "mysqlnd", "pdo_mysql", "mysqli", "zip"]
        );
        assert!(result.modules[0].zend);
        assert!(result.modules[..5].iter().all(|m| m.default_enabled));
        assert!(!result.modules[5].default_enabled);
        assert_eq!(result.modules[5].path, dir.join("zip.so"));
        assert_eq!(result.xdebug, Some(dir.join("xdebug.so")));
        assert!(result.base.contains("date.timezone=UTC"));
        assert!(result.base.ends_with("[PHP]\n"));
        assert!(!result.base.contains("extension"));
        assert!(!result.base.contains("xdebug"));
        for (name, text) in files {
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), text);
        }
    }

    #[test]
    fn recognizes_pecl_outside_the_default_directory_without_relative_fallbacks() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("PECL modules");
        fs::create_dir(&dir).unwrap();
        let module = dir.join("imagick.so");
        fs::write(&module, []).unwrap();
        let mut ini = tempfile::NamedTempFile::new().unwrap();
        writeln!(
            ini,
            "extension=\"{}\" ; installed by PECL",
            module.display()
        )
        .unwrap();
        writeln!(ini, "extension=../imagick.so\nextension=https://example.test/zip.so\n[HOST=test.localhost]\nprecision=12").unwrap();
        let normal = Probe {
            extension_dir: "./ext".into(),
            ini: vec![ini.path().to_str().unwrap().into()],
            loaded: vec!["imagick".into()],
            ..Default::default()
        };
        let result = discover(&Probe::default(), &normal).unwrap();
        assert_eq!(result.modules.len(), 1);
        assert_eq!(result.modules[0].path, module);
        assert!(result.modules[0].default_enabled);
        assert!(!result.base.contains("precision=12"));
        assert!(!result.base.contains("[HOST="));
        assert!(result.base.ends_with("[PHP]\n"));
        assert!(library("../imagick.so", &dir).is_none());
        assert!(library("https://example.test/zip.so", &dir).is_none());
    }

    #[test]
    fn an_unconfigured_build_gets_dependencies_before_drivers_but_no_test_modules() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["mysqli", "mysqlnd", "zend_test", "opcache"] {
            fs::write(dir.path().join(format!("{name}.so")), []).unwrap();
        }
        let clean = Probe {
            extension_dir: dir.path().to_str().unwrap().to_string(),
            loaded: vec!["Zend OPcache".into()],
            ..Default::default()
        };
        let result = discover(&clean, &Probe::default()).unwrap();
        assert_eq!(result.modules.len(), 2);
        assert_eq!(result.modules[0].name, "mysqlnd");
        assert_eq!(result.modules[1].name, "mysqli");
        assert!(!result.modules.iter().any(|module| module.default_enabled));
    }
}
