//! Release discovery is independent of the workspace lock. The webview selects
//! a name and version only. URLs, archive bounds and installer policy stay here.
use super::*;
use std::{
    cmp::Reverse,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const DAY: u64 = 24 * 60 * 60;
const MAX_METADATA: u64 = 4 * 1024 * 1024;
const MAX_RELEASES: usize = 32;
static WORDPRESS_CHECK: Mutex<()> = Mutex::new(());
static JOOMLA_CHECK: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
pub struct TemplateCatalog {
    parent: String,
    templates: Vec<Template>,
    wordpress: Status,
    joomla: Status,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    checked_at: Option<u64>,
    stale: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    pub(super) version: String,
    pub(super) size: u64,
    pub(super) checksum: String,
    pub(super) min_php: String,
}

impl From<&Template> for Release {
    fn from(pin: &Template) -> Self {
        Self {
            version: pin.version.clone(),
            size: pin.size,
            checksum: pin.hash.clone(),
            min_php: pin.min_php.clone(),
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cache {
    checked_at: u64,
    releases: Vec<Release>,
    // An open wizard may still have an earlier selection on its review step.
    previous: Vec<Release>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) fn version_parts(version: &str) -> Option<[u32; 3]> {
    let mut result = [0; 3];
    let mut count = 0;
    for (index, part) in version.split('.').enumerate() {
        if part.len() > 4
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        *result.get_mut(index)? = part.parse().ok()?;
        count += 1;
    }
    (count >= 2 && result[0] > 0).then_some(result)
}

pub(super) fn archive_url(id: TemplateId, version: &str) -> String {
    match id {
        Wordpress => format!("https://downloads.wordpress.org/release/wordpress-{version}.zip"),
        Joomla => format!("https://github.com/joomla/joomla-cms/releases/download/{version}/Joomla_{version}-Stable-Full_Package.zip"),
        Php => unreachable!("PHP starter has no archive"),
    }
}

// Limit decoded bytes too, including on curl builds which only enforce
// --max-filesize on the compressed response.
pub(super) fn metadata(url: &str) -> Result<String, String> {
    for compressed in [true, false] {
        let mut cmd = crate::packages::curl(url, MAX_METADATA, 15)?;
        if compressed {
            cmd.arg("--compressed");
        }
        let mut child = cmd
            .args([
                "--user-agent",
                concat!("LiteAMP/", env!("CARGO_PKG_VERSION")),
                "--max-redirs",
                "3",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not run curl to check releases.")?;
        let mut data = Vec::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(MAX_METADATA + 1)
            .read_to_end(&mut data);
        let status = child.wait().map_err(err)?;
        if compressed && status.code() == Some(2) {
            // Some older curl builds don't support compression.
            continue;
        }
        if !status.success() || read.is_err() || data.len() as u64 > MAX_METADATA {
            break;
        }
        return String::from_utf8(data).map_err(|_| "Invalid release metadata.".into());
    }
    Err("Could not download release details. Check your internet connection and try again.".into())
}

impl Release {
    fn valid(&self, id: TemplateId) -> bool {
        let Some([major, _, _]) = version_parts(&self.version) else {
            return false;
        };
        if !(1024 * 1024..=128 * 1024 * 1024).contains(&self.size)
            || !self.checksum.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return false;
        }
        // Local cache data receives the same bounds as the network response.
        // Older PHP policy and the legacy Joomla archive are compiled in.
        match id {
            Wordpress => {
                major >= 6
                    && matches!(self.checksum.len(), 40 | 64)
                    && version_parts(&self.min_php).is_some_and(|v| v >= [7, 4, 4])
            }
            Joomla => {
                self.version.matches('.').count() == 2
                    && self.checksum.len() == 64
                    && matches!((major, self.min_php.as_str()), (6, "8.3") | (5, "8.1"))
            }
            Php => false,
        }
    }
}

fn file_path(data: &Path, id: TemplateId) -> PathBuf {
    data.join("cache/templates").join(match id {
        Wordpress => "wordpress-v1.json",
        Joomla => "joomla-v1.json",
        Php => unreachable!("PHP starter needs no catalog"),
    })
}

impl Cache {
    fn read(data: &Path, id: TemplateId) -> Self {
        let path = file_path(data, id);
        let parsed = fs::File::open(path).ok().and_then(|file| {
            let mut bytes = Vec::new();
            file.take(65537).read_to_end(&mut bytes).ok()?;
            if bytes.len() > 65536 {
                return None;
            }
            serde_json::from_slice::<Self>(&bytes).ok()
        });
        parsed
            .filter(|cache| {
                !cache.releases.is_empty()
                    && cache.releases.len() <= MAX_RELEASES
                    && cache.previous.len() <= MAX_RELEASES
                    && cache
                        .releases
                        .iter()
                        .chain(&cache.previous)
                        .all(|r| r.valid(id))
            })
            .unwrap_or_default()
    }

    fn status(&self, timestamp: u64) -> Status {
        let checked_at =
            (self.checked_at != 0 && self.checked_at <= timestamp).then_some(self.checked_at);
        Status {
            checked_at,
            stale: checked_at.is_none_or(|checked| timestamp - checked >= DAY),
        }
    }

    fn available(&self, id: TemplateId) -> Vec<Release> {
        let pins = BUILTINS
            .iter()
            .filter(|t| t.id == id && !t.legacy)
            .map(Release::from);
        latest(pins.chain(self.releases.iter().cloned()))
    }
}

// Preserve a branch if it ages out of a publisher's recent release window.
// Sort stably so a bundled SHA-256 always wins over matching cached metadata.
fn latest(releases: impl Iterator<Item = Release>) -> Vec<Release> {
    let mut ordered: Vec<_> = releases
        .filter_map(|r| Some((version_parts(&r.version)?, r)))
        .collect();
    ordered.sort_by_key(|(v, _)| Reverse(*v));
    let Some(([current, _, _], _)) = ordered.first() else {
        return vec![];
    };
    let current = *current;
    ordered.retain(|([major, _, _], _)| *major == current || *major + 1 == current);
    ordered.dedup_by_key(|([major, minor, _], _)| {
        (*major, if *major == current { *minor } else { 0 })
    });
    ordered.into_iter().map(|(_, r)| r).collect()
}

pub fn template_catalog(home: &Path, data: &Path) -> TemplateCatalog {
    let sites = home.join("Sites");
    let parent = if sites.is_dir() { &sites } else { home };
    let mut templates = Vec::new();
    let mut add = |id| {
        let cache = Cache::read(data, id);
        templates.extend(
            cache
                .available(id)
                .into_iter()
                .map(|r| Template::from_release(id, r)),
        );
        cache.status(now())
    };
    let wordpress = add(Wordpress);
    let joomla = add(Joomla);
    templates.extend(BUILTINS.iter().filter(|t| t.legacy || t.id == Php).cloned());
    TemplateCatalog {
        parent: parent.to_string_lossy().into_owned(),
        templates,
        wordpress,
        joomla,
    }
}

impl TemplateId {
    pub(super) fn select(self, data: &Path, version: &str) -> Result<Template, String> {
        if let Some(pin) = BUILTINS
            .iter()
            .find(|t| t.id == self && t.version == version)
        {
            return Ok(pin.clone());
        }
        if self != Php {
            let cache = Cache::read(data, self);
            if let Some(release) = cache
                .releases
                .into_iter()
                .chain(cache.previous)
                .find(|r| r.version == version)
            {
                return Ok(Template::from_release(self, release));
            }
        }
        Err(format!("Choose an available {} version.", self.name()))
    }
}

fn refresh(
    data: &Path,
    id: TemplateId,
    force: bool,
    fetch: impl FnOnce(&[Release]) -> Result<Vec<Release>, String>,
) -> Result<(), String> {
    let lock = match id {
        Wordpress => &WORDPRESS_CHECK,
        Joomla => &JOOMLA_CHECK,
        Php => return Err("The PHP starter has no releases.".into()),
    };
    let _guard = lock.lock().map_err(|_| "Could not check releases.")?;
    let stored = Cache::read(data, id);
    if !force && !stored.status(now()).stale {
        return Ok(());
    }
    let known = stored.available(id);
    let incoming = fetch(&known)?;
    if incoming.is_empty() || incoming.len() > MAX_RELEASES || incoming.iter().any(|r| !r.valid(id))
    {
        return Err("No valid releases were found.".into());
    }
    // Never replace a known archive with different bytes under the same version.
    for item in &incoming {
        if let Some(old) = known.iter().find(|r| r.version == item.version) {
            if item.checksum != old.checksum || item.size != old.size {
                return Err(
                    "The release checksum or size changed. Keeping the previous list.".into(),
                );
            }
        }
    }
    let releases = latest(known.iter().cloned().chain(incoming));
    if releases.len() > MAX_RELEASES {
        return Err("Unexpected number of releases.".into());
    }
    let previous = known
        .into_iter()
        .chain(stored.previous)
        .filter(|old| !releases.iter().any(|new| new.version == old.version))
        .take(MAX_RELEASES)
        .collect::<Vec<_>>();
    let next = Cache {
        checked_at: now(),
        releases,
        previous,
    };
    let path = file_path(data, id);
    private_dir(path.parent().unwrap())?;
    crate::write_atomic(&path, &serde_json::to_vec(&next).map_err(err)?)
}

pub fn refresh_template_catalog(
    home: &Path,
    data: &Path,
    id: TemplateId,
    force: bool,
) -> Result<TemplateCatalog, String> {
    refresh(data, id, force, |known| match id {
        Wordpress => wordpress::releases(known),
        Joomla => joomla::releases(),
        Php => unreachable!(),
    })?;
    Ok(template_catalog(home, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            size: 35_000_000,
            checksum: "ab".repeat(32),
            min_php: "8.3".into(),
        }
    }

    fn versions(data: &Path, id: TemplateId) -> Vec<String> {
        template_catalog(data, data)
            .templates
            .into_iter()
            .filter(|t| t.id == id)
            .map(|t| t.version)
            .collect()
    }

    #[test]
    fn refresh_survives_reopen_deduplicates_and_keeps_an_open_wizards_choice() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        refresh(data, Joomla, false, |_| {
            Ok(vec![release("6.3.1"), release("6.2.9")])
        })
        .unwrap();
        let first = template_catalog(data, data);
        assert!(first.wordpress.stale && !first.joomla.stale);
        assert!(first.joomla.checked_at.is_some());
        assert!(!serde_json::to_string(&first).unwrap().contains("checksum"));
        refresh(data, Joomla, false, |_| {
            panic!("fresh checks must be local")
        })
        .unwrap();
        refresh(data, Joomla, true, |_| {
            Ok(vec![release("6.3.2"), release("6.2.10")])
        })
        .unwrap();
        let list = versions(data, Joomla);
        assert_eq!(&list[0..2], ["6.3.2", "6.2.10"]);
        assert!(!list.contains(&"6.3.1".into()));
        assert!(list.contains(&"6.0.4".into()));
        assert_eq!(list.last().unwrap(), "3.10.12");
        assert_eq!(Joomla.select(data, "6.3.1").unwrap().hash, "ab".repeat(32));
        assert!(Wordpress.select(data, "6.3.1").is_err());
        assert_eq!(Joomla.select(data, "6.3.2").unwrap().size, 35_000_000);
        assert!(refresh(data, Php, true, |_| panic!("no PHP feed")).is_err());
    }

    #[test]
    fn wordpress_major_rollover_keeps_one_previous_and_checks_the_published_php_floor() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        refresh(data, Wordpress, false, |_| {
            Ok(vec![release("8.0"), release("7.9.1")])
        })
        .unwrap();
        refresh(data, Wordpress, true, |_| {
            Ok(vec![release("8.1"), release("8.0.4")])
        })
        .unwrap();
        assert_eq!(versions(data, Wordpress), ["8.1", "8.0.4", "7.9.1"]);
        let template = Wordpress.select(data, "8.1").unwrap();
        assert!(template.check_php("8.2.99", "WP").is_err());
        assert!(template.check_php("8.3.0", "WP").is_ok());
        assert_eq!(
            archive_url(Wordpress, &template.version),
            "https://downloads.wordpress.org/release/wordpress-8.1.zip"
        );
    }

    #[test]
    fn failed_or_damaged_feed_never_replaces_a_saved_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let path = file_path(data, Joomla);
        refresh(data, Joomla, true, |_| Ok(vec![release("6.3.4")])).unwrap();
        let saved = fs::read(&path).unwrap();
        for fail in [
            Err("offline".to_string()),
            Ok(vec![]),
            Ok(vec![release("../6.4.0")]),
            Ok(vec![release("6.4.0-rc")]),
            Ok(vec![release("7.0.0")]),
            Ok(vec![Release {
                checksum: "cd".repeat(32),
                ..release("6.3.4")
            }]),
        ] {
            assert!(refresh(data, Joomla, true, |_| fail).is_err());
            assert_eq!(fs::read(&path).unwrap(), saved);
        }
        refresh(data, Joomla, true, |_| Ok(vec![release("6.3.3")])).unwrap();
        assert_eq!(versions(data, Joomla)[0], "6.3.4");
        let mut corrupted = serde_json::from_slice::<serde_json::Value>(&saved).unwrap();
        corrupted["releases"][0]["url"] = "https://example.test/foreign.zip".into();
        fs::write(&path, serde_json::to_vec(&corrupted).unwrap()).unwrap();
        assert!(template_catalog(data, data).joomla.stale);
        assert!(Joomla.select(data, "6.3.4").is_err());
        assert_eq!(versions(data, Joomla)[0], "6.2.2");
        fs::write(path, b"truncated").unwrap();
        assert!(template_catalog(data, data).joomla.checked_at.is_none());
    }

    #[test]
    fn freshness_expires_after_one_day_and_recovers_from_clock_skew() {
        let cache = Cache {
            checked_at: 100,
            ..Default::default()
        };
        assert!(cache.status(99).stale);
        assert!(!cache.status(100 + DAY - 1).stale);
        assert!(cache.status(100 + DAY).stale);
    }

    #[test]
    fn wordpress_cache_requires_the_publisher_checksum_and_local_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let template = Template::from_release(
            Wordpress,
            Release {
                checksum: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
                size: 3,
                ..release("7.8.1")
            },
        );
        let path = dir.path().join("fixture.zip");
        let local = path.with_extension("zip.sha256");
        let cached = || template.cached_archive(&path, &|_| true).unwrap().is_some();
        fs::write(&path, b"abc").unwrap();
        assert!(!cached());
        fs::write(&local, "c".repeat(64)).unwrap();
        assert!(!cached());
        fs::write(&local, format!("{:x}", Sha256::digest(b"abc"))).unwrap();
        assert!(cached());
        fs::write(&path, b"xyz").unwrap();
        fs::write(&local, format!("{:x}", Sha256::digest(b"xyz"))).unwrap();
        assert!(!cached());
    }

    #[test]
    #[ignore = "fetches both official feeds and a real WordPress archive, then verifies offline reuse"]
    fn live_refresh_and_wordpress_download() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        for id in [Joomla, Wordpress] {
            refresh_template_catalog(data, data, id, false).unwrap();
            let list = versions(data, id);
            assert!(id.select(data, &list[0]).is_ok());
            eprintln!("{id:?} {list:?}");
        }
        let saved = template_catalog(data, data);
        assert!(!saved.joomla.stale && !saved.wordpress.stale);
        let real = wordpress::releases(&[]).unwrap().remove(0);
        let template = Template::from_release(Wordpress, real);
        drop(template.archive(data, &|_| true).unwrap());
        let cached = template
            .archive(data, &|ev| ev.phase != "download")
            .unwrap();
        assert_eq!(cached.metadata().unwrap().len(), template.size);
    }
}
