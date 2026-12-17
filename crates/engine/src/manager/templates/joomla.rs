//! The official release assets include the full ZIP's size and SHA-256.
//! One bounded request covers recent releases, including intervening betas.
use super::{archive_url, metadata, version_parts, Release, TemplateId};
use serde::Deserialize;

const FEED: &str = "https://api.github.com/repos/joomla/joomla-cms/releases?per_page=100";

#[derive(Deserialize)]
struct PublishedRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

fn full_package(item: PublishedRelease) -> Option<([u32; 3], Release)> {
    let version = item.tag_name;
    if item.draft || item.prerelease || version.matches('.').count() != 2 {
        return None;
    }
    let parts = version_parts(&version)?;
    let min_php = match parts[0] {
        6 => "8.3",
        5 => "8.1",
        // Joomla 3 stays pinned. A new major needs installer support first.
        _ => return None,
    };
    let url = archive_url(TemplateId::Joomla, &version);
    let filename = url.rsplit_once('/')?.1;
    let zip = item.assets.into_iter().find(|asset| {
        asset.name == filename && asset.browser_download_url == url && asset.state == "uploaded"
    })?;
    let sha = zip.digest.as_deref()?.strip_prefix("sha256:")?;
    if !(1024 * 1024..=128 * 1024 * 1024).contains(&zip.size)
        || sha.len() != 64
        || !sha.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    Some((
        parts,
        Release {
            version,
            size: zip.size,
            checksum: sha.to_ascii_lowercase(),
            min_php: min_php.to_owned(),
        },
    ))
}

fn parse(feed: &str) -> Result<Vec<Release>, String> {
    let rows: Vec<PublishedRelease> =
        serde_json::from_str(feed).map_err(|_| "Could not read the Joomla release list.")?;
    let mut packages: Vec<_> = rows.into_iter().filter_map(full_package).collect();
    if packages.is_empty() {
        return Err("No verified Joomla packages were available.".into());
    }
    packages.sort_unstable_by_key(|(parts, _)| std::cmp::Reverse(*parts));
    // Keep the latest patch for each 6.x minor, and only the newest 5.x.
    packages.dedup_by_key(|([major, minor, _], _)| (*major, if *major == 6 { *minor } else { 0 }));
    Ok(packages.into_iter().map(|(_, release)| release).collect())
}

pub(super) fn releases() -> Result<Vec<Release>, String> {
    parse(&metadata(FEED)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn row(version: &str) -> Value {
        let name = format!("Joomla_{version}-Stable-Full_Package.zip");
        json!({
            "tag_name": version, "draft": false, "prerelease": false,
            "assets": [{
                "name": name, "state": "uploaded", "size": 35460815,
                "digest": format!("sha256:{}", "AB".repeat(32)),
                "browser_download_url": format!("https://github.com/joomla/joomla-cms/releases/download/{version}/{name}")
            }]
        })
    }

    #[test]
    fn newest_stable_full_packages_per_supported_series() {
        let mut rows = [
            "6.1.4",
            "6.10.1",
            "6.2.9",
            "5.3.99",
            "6.2.10",
            "5.4.12",
            "6.10.0",
            "6.11.0-rc1",
            "6.03.0",
            "6.12",
            "6.13.1",
            "6.14.0",
            "7.0.0",
            "3.10.12",
        ]
        .map(row);
        rows[10]["draft"] = json!(true);
        rows[11]["prerelease"] = json!(true);
        let releases = parse(&json!(rows).to_string()).unwrap();
        assert_eq!(
            releases
                .iter()
                .map(|r| (r.version.as_str(), r.min_php.as_str()))
                .collect::<Vec<_>>(),
            [
                ("6.10.1", "8.3"),
                ("6.2.10", "8.3"),
                ("6.1.4", "8.3"),
                ("5.4.12", "8.1")
            ]
        );
        assert_eq!(releases[0].checksum, "ab".repeat(32));
        assert_eq!(releases[0].size, 35460815);
    }

    #[test]
    fn rejects_wrong_assets_unverified_archives_and_invalid_feeds() {
        for (key, value) in [
            (
                "browser_download_url",
                json!("https://example.net/archive.zip"),
            ),
            ("name", json!("Joomla_6.2.2-Stable-Update_Package.zip")),
            ("state", json!("starter")),
            ("size", json!(1_048_575)),
            ("size", json!(1_000_000_000)),
            ("digest", Value::Null),
            ("digest", json!("sha256:abc")),
            ("digest", json!(format!("sha256:{}", "z".repeat(64)))),
            ("digest", json!(format!("sha512:{}", "1".repeat(64)))),
        ] {
            let mut release = row("6.2.2");
            release["assets"][0][key] = value;
            assert!(parse(&json!([release]).to_string()).is_err(), "{key}");
        }
        for bad in [
            "[]",
            "{}",
            "<html>",
            r#"{"message":"API rate limit exceeded"}"#,
        ] {
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    #[ignore = "contacts the official Joomla release feed"]
    fn live_joomla_releases() {
        let feed = releases().unwrap();
        assert!(feed[0].version.starts_with("6."));
        for release in feed {
            assert_eq!(release.checksum.len(), 64);
            assert!(release.size > 0);
            eprintln!("Joomla {} ({} bytes)", release.version, release.size);
        }
    }
}
