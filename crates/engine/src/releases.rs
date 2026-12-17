//! Discover stable Windows x64 runtime archives without downloading the archives.
//! Only use metadata to select versions and filenames. Download hosts are fixed.

use crate::{
    packages::{download_size, fetch_text, Release},
    ServiceId,
};
use serde_json::Value;

const PHP: &str = "https://downloads.php.net/~windows/releases";
const EDB: &str = "https://get.enterprisedb.com/postgresql/";
const SCOOP: &str = "https://raw.githubusercontent.com/ScoopInstaller/Main/master/bucket";

pub fn latest(id: ServiceId) -> Result<Release, String> {
    let (version, url, sha256) = match id {
        ServiceId::Apache => apache()?,
        ServiceId::Php => php(&json(&format!("{PHP}/releases.json"))?)?,
        ServiceId::Mysql => mysql()?,
        ServiceId::Postgresql => postgres()?,
    };
    let size = download_size(&url)?;
    if size == 0 {
        return Err("The provider returned an empty runtime archive.".into());
    }
    Ok(Release {
        id,
        version,
        url,
        size,
        sha256,
    })
}

fn json(url: &str) -> Result<Value, String> {
    serde_json::from_str(fetch_text(url)?.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Unable to read release metadata from {url}. {e}"))
}

fn sha256(s: &str) -> Result<String, String> {
    if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(s.to_ascii_lowercase())
    } else {
        Err("Missing or invalid SHA-256 from the runtime provider.".into())
    }
}

fn number(s: &str) -> Option<u32> {
    if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

// Numeric components sort 8.10 after 8.9 and exclude alpha, beta and RC builds.
fn version_parts(s: &str) -> Option<Vec<u32>> {
    s.split('.').take(5).map(number).collect()
}

fn php(releases: &Value) -> Result<(String, String, String), String> {
    let (_, version, entry) = releases
        .as_object()
        .ok_or("Missing PHP releases.")?
        .values()
        .filter_map(|entry| {
            let version = entry["version"].as_str()?;
            let parts = version_parts(version)?;
            (parts.len() == 3).then_some((parts, version, entry))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .ok_or("No stable PHP release listed.")?;
    let (compiler, zip) = entry
        .as_object()
        .ok_or("Missing PHP build list.")?
        .iter()
        .filter_map(|(key, build)| {
            let vs = number(key.strip_prefix("ts-vs")?.strip_suffix("-x64")?)?;
            Some((vs, &build["zip"]))
        })
        .max_by_key(|(vs, _)| *vs)
        .ok_or("No thread-safe x64 PHP build listed.")?;
    let file = format!("php-{version}-Win32-vs{compiler}-x64.zip");
    if zip["path"].as_str() != Some(&file) {
        return Err("Unexpected PHP archive name.".into());
    }
    let hash = sha256(zip["sha256"].as_str().unwrap_or_default())?;
    Ok((version.into(), format!("{PHP}/archives/{file}"), hash))
}

fn apache_url(version: &str, filename: &str) -> Option<String> {
    if version_parts(version)?.len() != 3 {
        return None;
    }
    let build = filename
        .strip_prefix(&format!("httpd-{version}-"))?
        .strip_suffix(".zip")?;
    let (date, platform) = build.split_once('-')?;
    let (arch, vs) = platform.split_once("-VS")?;
    if date.len() != 6 || !arch.eq_ignore_ascii_case("win64") {
        return None;
    }
    number(date)?;
    number(vs)?;
    Some(format!(
        "https://www.apachelounge.com/download/VS{vs}/binaries/{filename}"
    ))
}

fn apache() -> Result<(String, String, String), String> {
    let manifest = json(&format!("{SCOOP}/apache.json"))?;
    let version = manifest["version"].as_str().unwrap_or_default();
    let build = &manifest["architecture"]["64bit"];
    let filename = build["url"]
        .as_str()
        .and_then(|url| url.rsplit('/').next())
        .ok_or("No x64 Apache filename listed.")?;
    let url = apache_url(version, filename).ok_or("Unexpected Apache archive name.")?;
    let hash = sha256(build["hash"].as_str().unwrap_or_default())?;
    let report = fetch_text(&format!("{url}.txt"))?;
    let header = format!("SHA256-Checksum for: {filename}:");
    let mut lines = report.lines().map(str::trim);
    let provider = lines
        .find(|s| *s == header)
        .and_then(|_| lines.next())
        .ok_or("No SHA-256 in the Apache Lounge release report.")?;
    if sha256(provider)? != hash {
        return Err("Apache Lounge and Scoop disagree on the release checksum.".into());
    }
    Ok((version.into(), url, hash))
}

fn postgres_archive(page: &str) -> Option<(&str, &str)> {
    // EDB's links have a numeric packaging revision after the PostgreSQL version.
    let prefix = format!("href=\"{EDB}");
    page.split(&prefix)
        .skip(1)
        .filter_map(|entry| {
            let file = entry.split_once('"')?.0.strip_suffix(".sha256")?;
            let (version, revision) = file
                .strip_prefix("postgresql-")?
                .strip_suffix("-windows-x64-binaries.zip")?
                .split_once('-')?;
            let parts = version_parts(version)?;
            let revision = number(revision)?;
            (parts.len() == 2).then_some(((parts, revision), version, file))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, version, file)| (version, file))
}

fn postgres() -> Result<(String, String, String), String> {
    let page = fetch_text("https://www.enterprisedb.com/download-postgresql-binaries")?;
    let (version, file) =
        postgres_archive(&page).ok_or("No stable PostgreSQL x64 archive listed by EDB.")?;
    let url = format!("{EDB}{file}");
    let report = fetch_text(&format!("{url}.sha256"))?;
    let mut fields = report.split_whitespace();
    let hash = sha256(fields.next().unwrap_or_default())?;
    if fields.next() != Some(file) || fields.next().is_some() {
        return Err("Unexpected PostgreSQL checksum filename.".into());
    }
    Ok((version.into(), url, hash))
}

fn mysql() -> Result<(String, String, String), String> {
    // Scoop publishes the MSI, so only use its version to locate Oracle's ZIP.
    let manifest = json(&format!("{SCOOP}/mysql.json"))?;
    let version = manifest["version"].as_str().unwrap_or_default();
    let parts = version_parts(version)
        .filter(|v| matches!(v.len(), 3 | 4))
        .ok_or("Invalid MySQL release version.")?;
    let url = format!(
        "https://cdn.mysql.com/Downloads/MySQL-{}.{}/mysql-{version}-winx64.zip",
        parts[0], parts[1]
    );
    let signature = fetch_text(&format!("{url}.asc"))?;
    if !signature
        .trim()
        .starts_with("-----BEGIN PGP SIGNATURE-----")
        || !signature.trim().ends_with("-----END PGP SIGNATURE-----")
    {
        return Err("Oracle has not published a MySQL signature for this archive.".into());
    }
    // The installer must verify the detached signature before extraction.
    Ok((version.into(), url, String::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_latest_stable_thread_safe_php() {
        let mut data = serde_json::json!({
            "old": {"version":"8.9.16"},
            "stable": {"version":"8.10.1", "ts-vs19-x64":{"zip":{
                "path":"php-8.10.1-Win32-vs19-x64.zip", "sha256":"AB".repeat(32)
            }}},
            "preview": {"version":"8.11.0RC1"}
        });
        let (version, url, hash) = php(&data).unwrap();
        assert_eq!(version, "8.10.1");
        assert!(url.ends_with("/php-8.10.1-Win32-vs19-x64.zip"));
        assert_eq!(hash, "ab".repeat(32));
        data["stable"]["ts-vs19-x64"]["zip"]["path"] = "../php.zip".into();
        assert!(php(&data).is_err());
    }

    #[test]
    fn rejects_unexpected_apache_builds_and_checksums() {
        let file = "httpd-2.4.72-261209-Win64-VS18.zip";
        assert!(apache_url("2.4.72", file).is_some());
        assert!(apache_url("2.4.73", file).is_none());
        assert!(apache_url("2.4.72", &file.replace("Win64", "Win32")).is_none());
        assert!(apache_url("2.4.72", &file.replace("VS18", "VS18/other")).is_none());
        assert!(sha256(&"0".repeat(63)).is_err());
        assert!(sha256(&"z".repeat(64)).is_err());
    }

    #[test]
    fn ranks_stable_postgres_archives_by_release_then_revision() {
        let page = ["19.1-1", "20beta1-3", "18.11-2", "19.1-10", "19.1-9"]
            .map(|v| format!(r#"<a href="{EDB}postgresql-{v}-windows-x64-binaries.zip.sha256">"#))
            .join("");
        let (version, file) = postgres_archive(&page).unwrap();
        assert_eq!(version, "19.1");
        assert_eq!(file, "postgresql-19.1-10-windows-x64-binaries.zip");
    }

    fn check(id: ServiceId) {
        let release = latest(id).unwrap();
        assert_eq!(release.id, id);
        assert!(release.url.starts_with("https://") && release.url.ends_with(".zip"));
        assert!(release.size > 1_000_000);
        assert_eq!(release.sha256.is_empty(), id == ServiceId::Mysql);
        eprintln!("{} ({} bytes)", release.url, release.size);
    }

    #[test]
    #[ignore = "queries Scoop and Apache Lounge"]
    fn live_apache() {
        check(ServiceId::Apache);
    }

    #[test]
    #[ignore = "queries PHP Downloads"]
    fn live_php() {
        check(ServiceId::Php);
    }

    #[test]
    #[ignore = "queries EDB"]
    fn live_postgres() {
        check(ServiceId::Postgresql);
    }

    #[test]
    #[ignore = "queries Scoop and Oracle"]
    fn live_mysql() {
        check(ServiceId::Mysql);
    }
}
