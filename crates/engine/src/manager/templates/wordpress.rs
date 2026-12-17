//! The WordPress update API includes one full English package per branch.
//! Never pass a URL supplied by the feed to curl.
use super::{archive_url, metadata, version_parts, Release, TemplateId};
use crate::packages::download_size;
use serde_json::Value;

const FEED: &str = "https://api.wordpress.org/core/version-check/1.7/";

struct Offer<'a> {
    version: &'a str,
    parts: [u32; 3],
    min_php: &'a str,
    current: bool,
}

fn offer(row: &Value) -> Option<Offer<'_>> {
    let current = match row["response"].as_str()? {
        "upgrade" => true,
        "autoupdate" => false,
        _ => return None,
    };
    let version = row["version"].as_str()?;
    let parts = version_parts(version)?;
    if row["current"] != version || row["locale"] != "en_US" {
        return None;
    }
    // WordPress also uses its short domain for automatic update packages.
    let full = row["packages"]["full"].as_str()?;
    if row["download"] != full
        || (full != archive_url(TemplateId::Wordpress, version)
            && full != format!("https://downloads.w.org/release/wordpress-{version}.zip"))
    {
        return None;
    }
    let php = row["php_version"].as_str()?;
    // The LiteAMP installer also needs modern MySQL authentication.
    let min_php = if version_parts(php)? < [7, 4, 4] {
        "7.4.4"
    } else {
        php
    };
    Some(Offer {
        version,
        parts,
        min_php,
        current,
    })
}

fn select(feed: &Value) -> Result<Vec<Offer<'_>>, String> {
    let rows = feed["offers"]
        .as_array()
        .filter(|rows| rows.len() <= 256)
        .ok_or("Invalid WordPress update feed.")?;
    let mut offers: Vec<_> = rows.iter().filter_map(offer).collect();
    offers.sort_by_key(|item| std::cmp::Reverse((item.parts, item.current)));
    let major = offers
        .first()
        .filter(|item| item.current)
        .ok_or("Missing current WordPress release.")?
        .parts[0];
    offers.dedup_by_key(|item| (item.parts[0], item.parts[1]));
    // Retain only the newest release from the previous major. If the feed
    // looks incomplete, preserve the working catalog instead of replacing it.
    let previous = offers
        .iter()
        .position(|item| item.parts[0] == major - 1)
        .ok_or("Missing previous WordPress release.")?;
    if previous >= 12 {
        return Err("Unexpected number of WordPress branches.".into());
    }
    offers.truncate(previous + 1);
    Ok(offers)
}

fn sha1(body: &str) -> Result<String, String> {
    let hash = body.trim();
    if hash.len() != 40 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid WordPress archive checksum.".into());
    }
    Ok(hash.to_ascii_lowercase())
}

fn resolve(item: &Offer<'_>, known: &[Release]) -> Result<Release, String> {
    if let Some(pin) = known.iter().find(|p| p.version == item.version) {
        return Ok(Release {
            min_php: item.min_php.into(),
            ..pin.clone()
        });
    }
    // WordPress publishes .sha1 and .md5 for its full ZIPs. Keep existing
    // SHA-256 pins above, and check both HTTPS metadata sources for new ZIPs.
    let url = archive_url(TemplateId::Wordpress, item.version);
    let checksum = sha1(&metadata(&format!("{url}.sha1"))?)?;
    let size = download_size(&url)?;
    if !(1024 * 1024..=128 * 1024 * 1024).contains(&size) {
        return Err("Unexpected WordPress archive size.".into());
    }
    Ok(Release {
        version: item.version.into(),
        size,
        checksum,
        min_php: item.min_php.into(),
    })
}

pub(super) fn releases(known: &[Release]) -> Result<Vec<Release>, String> {
    let feed: Value =
        serde_json::from_str(&metadata(FEED)?).map_err(|_| "Invalid WordPress update feed.")?;
    let offers = select(&feed)?;
    let mut result = Vec::with_capacity(offers.len());
    // A security update can change several branches at once. Limit concurrent
    // probes and never download an archive just to build the version picker.
    for batch in offers.chunks(4) {
        std::thread::scope(|scope| {
            let workers: Vec<_> = batch
                .iter()
                .map(|item| scope.spawn(move || resolve(item, known)))
                .collect();
            for worker in workers {
                result.push(
                    worker
                        .join()
                        .map_err(|_| "Could not check WordPress packages.")??,
                );
            }
            Ok::<(), String>(())
        })?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(version: &str, current: bool) -> Value {
        let host = if current {
            "downloads.wordpress.org"
        } else {
            "downloads.w.org"
        };
        let url = format!("https://{host}/release/wordpress-{version}.zip");
        json!({
            "response": if current { "upgrade" } else { "autoupdate" },
            "locale": "en_US", "version": version, "current": version,
            "php_version": "7.4", "download": url, "packages": {"full": url}
        })
    }

    #[test]
    fn selects_stable_branches_in_numeric_order_and_keeps_sha256_pins() {
        let mut current = row("8.2", true);
        current["php_version"] = json!("8.1.12");
        let feed = json!({"offers": [
            row("7.9.20", false), row("8.1.2", false), row("8.2", false),
            row("8.3-RC1", false), row("6.9.12", false), row("8.0.1", false),
            current, row("8.1.11", false), row("7.10.1", false)
        ]});
        let selected = select(&feed).unwrap();
        assert_eq!(
            selected.iter().map(|o| o.version).collect::<Vec<_>>(),
            ["8.2", "8.1.11", "8.0.1", "7.10.1"]
        );
        assert_eq!(selected[0].min_php, "8.1.12");
        assert_eq!(selected[1].min_php, "7.4.4");
        let pin = Release {
            version: "8.2".into(),
            size: 25_000_000,
            min_php: "8.1.12".into(),
            checksum: "a".repeat(64),
        };
        assert_eq!(
            resolve(&selected[0], std::slice::from_ref(&pin)).unwrap(),
            pin
        );
    }

    #[test]
    fn rejects_incomplete_feeds_malformed_versions_and_unexpected_packages() {
        assert!(select(&json!({"offers": [row("7.2", true)]})).is_err());
        assert!(select(&json!({"offers": [row("7.2", false), row("6.9", false)]})).is_err());
        for version in ["7.2-beta", "7.02", "../7.2", "7.2?x", "7.2.0.0"] {
            assert!(offer(&row(version, true)).is_none());
        }
        let mut wrong = row("7.2", true);
        wrong["packages"]["full"] = json!("https://example.org/wordpress-7.2.zip");
        wrong["download"] = wrong["packages"]["full"].clone();
        assert!(offer(&wrong).is_none());
        for key in ["php_version", "response", "locale", "current", "download"] {
            let mut broken = row("7.2", true);
            broken[key] = json!("unexpected");
            assert!(offer(&broken).is_none());
        }
        assert_eq!(
            sha1(&format!("{}\r\n", "AB".repeat(20))).unwrap(),
            "ab".repeat(20)
        );
        for invalid in ["", &"0".repeat(39), &"g".repeat(40), &"0".repeat(64)] {
            assert!(sha1(invalid).is_err());
        }
    }

    #[test]
    #[ignore = "checks official WordPress JSON, SHA-1 and ZIP headers over HTTPS"]
    fn live_wordpress_metadata() {
        let found = releases(&[]).unwrap();
        assert!(found.len() >= 2);
        assert!(found.iter().all(|release| release.checksum.len() == 40));
    }
}
