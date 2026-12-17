//! Read-only checks. LiteAMP never installs or starts system packages here.

use crate::ServiceId;
use std::{fs, os::unix::fs::MetadataExt, process::Command};

#[cfg(target_os = "linux")]
pub use apt::{check, guidance, installed};
#[cfg(target_os = "macos")]
pub use homebrew::{check, guidance, installed};

// Keep PATH, package hooks supplied via environment variables and user curl
// settings out of the update check. Callers use fixed system executable paths.
fn run(path: &str, args: &[&str]) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("{path} is unavailable. {e}"))?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
        return Err(format!("Cannot verify ownership of {path}."));
    }
    let output = Command::new(path)
        .env_clear()
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("{path} could not retrieve package information."));
    }
    String::from_utf8(output.stdout).map_err(|_| "Invalid package metadata.".into())
}

fn version(s: &str) -> Option<&str> {
    let s = s.split_once(':').map_or(s, |(_, v)| v);
    let v = s.split(['-', '+', '_']).next()?;
    let mut parts = v.split('.');
    if (2..=4).contains(&parts.clone().count())
        && parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        Some(v)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
mod apt {
    use super::*;

    const APT: &str = "/usr/bin/apt-cache";

    fn package(id: ServiceId) -> &'static str {
        match id {
            ServiceId::Apache => "apache2",
            ServiceId::Php => "php-fpm php-cli php-mysql php-pgsql",
            ServiceId::Mysql => "mysql-server",
            ServiceId::Postgresql => "postgresql",
        }
    }

    pub fn guidance(id: ServiceId) -> String {
        if !std::path::Path::new(APT).is_file() {
            return "Use your distribution’s package manager, then select the executable path."
                .into();
        }
        format!(
            "Refresh package lists with sudo apt update. Check availability with apt-cache policy {}",
            package(id)
        )
    }

    fn policy(id: ServiceId) -> Result<String, String> {
        // Query the actual server packages. The php-fpm and postgresql
        // metapackages have their own versions unrelated to patch releases.
        let query = match id {
            ServiceId::Php => r"^php[0-9]+\.[0-9]+-fpm$",
            ServiceId::Postgresql => "^postgresql-[0-9]+$",
            _ => package(id),
        };
        run(
            APT,
            &[
                "-o",
                "Dir::Cache::pkgcache=",
                "-o",
                "Dir::Cache::srcpkgcache=",
                "policy",
                query,
            ],
        )
    }

    fn newest<'a>(output: &'a str, field: &str) -> Option<&'a str> {
        output
            .lines()
            .filter_map(|line| version(line.trim().strip_prefix(field)?.trim()))
            .max_by_key(|v| {
                v.split('.')
                    .filter_map(|n| n.parse::<u32>().ok())
                    .collect::<Vec<_>>()
            })
    }

    pub fn installed(id: ServiceId) -> Option<String> {
        newest(&policy(id).ok()?, "Installed:").map(str::to_owned)
    }

    #[test]
    fn distinguishes_installed_and_available_php_fpm() {
        let listing = "php7.4-fpm:\n  Installed: (none)\n  Candidate: (none)\n\
                       php8.4-fpm:\n  Installed: 8.4.10-1\n  Candidate: 8.4.12-2\n\
                       php8.5-fpm:\n  Installed: (none)\n  Candidate: 8.5.4-0ubuntu1";
        assert_eq!(newest(listing, "Installed:"), Some("8.4.10"));
        assert_eq!(newest(listing, "Candidate:"), Some("8.5.4"));
    }

    pub fn check(id: ServiceId) -> Result<(String, String), String> {
        let output = policy(id).map_err(|_| guidance(id))?;
        let v = newest(&output, "Candidate:")
            .ok_or_else(|| format!("No APT candidate found. {}", guidance(id)))?;
        let mut numbers = v.split('.');
        let major = numbers.next().unwrap_or_default();
        let minor = numbers.next().unwrap_or_default();
        let packages = match id {
            ServiceId::Php => {
                let php = format!("php{major}.{minor}");
                format!("{php}-cli {php}-fpm {php}-mysql {php}-pgsql")
            }
            ServiceId::Postgresql => format!("postgresql-{major}"),
            _ => package(id).into(),
        };
        Ok((
            v.into(),
            format!("From local APT lists. Run sudo apt update && sudo apt install {packages}"),
        ))
    }
}

#[cfg(any(target_os = "macos", test))]
mod homebrew {
    use super::*;
    use serde_json::Value;

    fn formula(id: ServiceId) -> &'static str {
        match id {
            ServiceId::Apache => "httpd",
            ServiceId::Php => "php",
            ServiceId::Mysql => "mysql",
            ServiceId::Postgresql => "postgresql",
        }
    }

    pub fn guidance(id: ServiceId) -> String {
        format!(
            "Use brew install {} or brew upgrade {}",
            formula(id),
            formula(id)
        )
    }

    pub fn installed(id: ServiceId) -> Option<String> {
        ["/opt/homebrew", "/usr/local"].iter().find_map(|prefix| {
            let link = fs::read_link(format!("{prefix}/opt/{}", formula(id))).ok()?;
            version(link.file_name()?.to_str()?).map(str::to_owned)
        })
    }

    fn metadata(name: &str) -> Result<Value, String> {
        let url = format!("https://formulae.brew.sh/api/formula/{name}.json");
        let body = run(
            "/usr/bin/curl",
            &[
                "--disable",
                "--proto",
                "=https",
                "--fail",
                "--silent",
                "--connect-timeout",
                "8",
                "--max-time",
                "20",
                "--max-filesize",
                "1048576",
                &url,
            ],
        )?;
        serde_json::from_str(&body).map_err(|_| "Invalid Homebrew formula metadata.".into())
    }

    pub fn check(id: ServiceId) -> Result<(String, String), String> {
        // Homebrew's JSON API requires the versioned PostgreSQL name. The
        // versioned_formulae list also links newer stable major versions.
        let data = if id == ServiceId::Postgresql {
            let entry = metadata("postgresql@19")?;
            let newer = entry["versioned_formulae"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str()?.strip_prefix("postgresql@")?.parse::<u32>().ok())
                .filter(|&n| n > 19)
                .max();
            match newer {
                Some(major) => metadata(&format!("postgresql@{major}"))?,
                None => entry,
            }
        } else {
            metadata(formula(id))?
        };
        let stable = data["versions"]["stable"]
            .as_str()
            .and_then(version)
            .ok_or("Homebrew did not report a stable version.")?;
        Ok((stable.into(), guidance(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_distribution_and_brew_versions() {
        assert_eq!(version("2:8.5.3-0ubuntu1"), Some("8.5.3"));
        assert_eq!(version("19.0_2"), Some("19.0"));
        assert_eq!(version("26.10.0.1"), Some("26.10.0.1"));
        assert_eq!(version("19beta1"), None);
        assert_eq!(version("8.5; echo invalid"), None);
    }

    #[test]
    #[ignore = "queries Homebrew formula metadata over HTTPS"]
    fn live_homebrew() {
        for id in [
            ServiceId::Apache,
            ServiceId::Php,
            ServiceId::Mysql,
            ServiceId::Postgresql,
        ] {
            eprintln!(
                "{:?} {:?}",
                homebrew::check(id).unwrap(),
                homebrew::installed(id)
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires APT with Apache, MySQL and PostgreSQL packages available"]
    fn live_apt() {
        for id in [ServiceId::Apache, ServiceId::Mysql, ServiceId::Postgresql] {
            eprintln!("{:?} {:?}", check(id).unwrap(), installed(id));
        }
        eprintln!("{:?}", check(ServiceId::Php));
    }
}
