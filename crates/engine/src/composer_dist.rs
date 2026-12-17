//! One workspace-local Composer 2 PHAR. Neither checking for updates nor
//! verifying an installation runs PHP or reads a project's composer.json.
use crate::{
    config::private_dir,
    packages::{curl, download_size, download_with_command, fetch_text},
    write_atomic,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use ring::signature;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 16 * 1024 * 1024;
const CANCELLED: &str = "Composer installation cancelled.";
const INVALID: &str = "Composer failed verification. Reinstall Composer in LiteAMP.";

// Composer's tags key, https://composer.github.io/releases.pub, encoded as
// PKCS#1 RSAPublicKey for ring. Never download a trust key beside the PHAR.
const TAGS_KEY: &str = concat!(
    "MIICCgKCAgEA0Vi/2K6apCVj76nCnCl2MQUPdK+A9eqkYBacXo2wQBYmyVlXm2/n/ZsX6pCLYPQT",
    "Hyr5jXbkQzBw8SKqPdlhvA7NpbMeNCz7wP/AobvUXM8xQuXKbMDTY2uZ4O7sM+PfGbptKPBGLe8Z",
    "8d2sUnTObXtX6Lrj13wkRto7st/w/Yp33RHe9SlqkiiS4MsH1jBkcIkEHsRaveZzedUaxY0Mmba0",
    "uPhGUInpPzEHwrYqBBEtWvP97t2vtfx8I5qv28kh0Y6t+jnjL1Urid2iuQZfnoCMFIOu4vksK5Hx",
    "JxxrN0GOmGmwVQjOOtxkwikNiotZGPR4KsVj8NnBrLX7oGuMnQvGciiu+KoC2r3HDBrpDeBVdOWx",
    "DzT5R4iI0KoLzFh2pKqwbY+obNPS2bj+2dgJrV3V5Jjry42QOCBN3c88wU1PKftOLj2ECpewY6vn",
    "E478IipiEu7EAdK8Zwj2LmTrRKQUSa9k7ggBkYZWAeO/2Ag0ey3g2bg7eqk+sHEq5ynIXd5lhv6t",
    "C5PBdHlWipDKtl2IxiEnejnOmAzGVivE1YGduYBjN+mjxDVy8KGBrjnz1JPgAvgdwJ2dYw4Rsc/e",
    "TzCFWGk/HM6a4f0IzBWbJ5ot0PIi4amk07IotBXDWwqDiQTwyuGCym5EqWQ2BD95RGv89BPD+2DL",
    "nJysngsvVaUCAwEAAQ==",
);

fn rank(version: &str) -> Option<(u32, u32)> {
    let (minor, patch) = version.strip_prefix("2.")?.split_once('.')?;
    let pair = (minor.parse().ok()?, patch.parse().ok()?);
    (version == format!("2.{}.{}", pair.0, pair.1)).then_some(pair)
}

fn select_release(json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Feed {
        #[serde(rename = "2")]
        releases: Vec<Release>,
    }
    #[derive(Deserialize)]
    struct Release {
        version: String,
        path: String,
        #[serde(default)]
        eol: bool,
    }
    let feed: Feed = serde_json::from_str(json).map_err(|_| "Invalid Composer release list.")?;
    feed.releases
        .into_iter()
        .filter(|r| !r.eol && r.path == format!("/download/{}/composer.phar", r.version))
        .filter_map(|r| Some((rank(&r.version)?, r.version)))
        .max()
        .map(|(_, version)| version)
        .ok_or("No stable Composer 2 release found.".into())
}

pub(crate) fn latest() -> Result<String, String> {
    select_release(&fetch_text("https://getcomposer.org/versions")?)
}

pub(crate) fn phar(home: &Path) -> PathBuf {
    home.join("runtimes/composer/composer.phar")
}

fn directory(home: &Path, create: bool) -> Result<Option<PathBuf>, String> {
    if !home.is_absolute() {
        return Err("Choose an absolute LiteAMP workspace path.".into());
    }
    let root = home.canonicalize().map_err(|e| e.to_string())?;
    let mut dir = home.to_owned();
    for part in ["runtimes", "composer"] {
        dir.push(part);
        if create {
            private_dir(&dir)?;
        } else if !dir.try_exists().map_err(|e| e.to_string())? {
            return Ok(None);
        }
        if !dir.is_dir()
            || !dir
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(&root)
        {
            return Err("Keep the Composer folder inside the LiteAMP workspace.".into());
        }
    }
    Ok(Some(dir))
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|_| INVALID)?;
    if !meta.is_file() || !(1..=limit).contains(&meta.len()) {
        return Err(INVALID.into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .map_err(|_| INVALID)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() as u64 != meta.len() {
        return Err(INVALID.into());
    }
    Ok(bytes)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn verified_version(bytes: &[u8], signature: &[u8]) -> Result<String, String> {
    let key = BASE64.decode(TAGS_KEY).map_err(|_| INVALID)?;
    signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA384, key)
        .verify(bytes, signature)
        .map_err(|_| INVALID)?;
    // Read Composer\Composer::VERSION from the signed archive itself. An old
    // signed release must not pass verification as a newer one.
    bytes
        .split(|&b| b == b'\n')
        .find_map(|line| {
            let value = line
                .strip_prefix(b"public const VERSION = '")?
                .strip_suffix(b"';")?;
            let version = std::str::from_utf8(value).ok()?;
            rank(version).map(|_| version.to_owned())
        })
        .ok_or(INVALID.into())
}

pub(crate) fn installed(home: &Path) -> Result<Option<String>, String> {
    let Some(dir) = directory(home, false)? else {
        return Ok(None);
    };
    let file = phar(home);
    if !file.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let bytes = read_file(&file, LIMIT)?;
    let receipt = dir.join(format!("{}.sig", digest(&bytes)));
    verified_version(&bytes, &read_file(&receipt, 512)?).map(Some)
}

pub(crate) fn install(
    home: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<String, String> {
    if !progress(0, 0) {
        return Err(CANCELLED.into());
    }
    install_version(home, latest()?, progress)
}

fn install_version(
    home: &Path,
    version: String,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Signature {
        sha384: String,
    }
    let mut notify = |n, total| {
        progress(n, total)
            .then_some(())
            .ok_or_else(|| CANCELLED.to_owned())
    };
    let target = rank(&version).ok_or("Invalid Composer release.")?;
    // A damaged installation may be repaired. A newer, verified one stays.
    if let Ok(Some(current)) = installed(home) {
        if rank(&current).is_some_and(|v| v >= target) {
            return Ok(current);
        }
    }
    notify(0, 0)?;
    let dir = directory(home, true)?.ok_or("Missing Composer folder.")?;
    let url = format!("https://getcomposer.org/download/{version}/composer.phar");
    let expected = fetch_text(&format!("{url}.sha256sum"))?;
    notify(0, 0)?;
    let receipt: Signature =
        serde_json::from_str(&fetch_text(&format!("{url}.sig"))?).map_err(|_| INVALID)?;
    let sig = BASE64.decode(receipt.sha384).map_err(|_| INVALID)?;
    notify(0, 0)?;
    // HEAD without compression gives the decoded size reported on disk.
    let total = download_size(&url)?;
    if !(1..=LIMIT).contains(&total) {
        return Err("Unexpected Composer download size.".into());
    }
    let staging = tempfile::NamedTempFile::new_in(&dir)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    download_with_command(curl(&url, LIMIT, 90)?.arg("--compressed"), &staging, |n| {
        if n > LIMIT {
            return Err("Composer download is too large.".into());
        }
        notify(n, total)
    })?;
    let bytes = read_file(&staging, LIMIT)?;
    let hash = digest(&bytes);
    if bytes.len() as u64 != total
        || !expected
            .split_ascii_whitespace()
            .eq([hash.as_str(), "composer.phar"])
        || verified_version(&bytes, &sig)? != version
    {
        return Err("Composer does not match the requested release. Retry the download.".into());
    }
    notify(total, total)?;
    // Receipts are addressed by the PHAR hash. If interrupted, the current
    // file and its receipt still agree. Only the final rename switches builds.
    write_atomic(&dir.join(format!("{hash}.sig")), &sig)?;
    write_atomic(&phar(home), &bytes)?;
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_stable_v2_numerically_and_never_follows_feed_urls() {
        let feed = r#"{
            "preview":[{"version":"2.12.0","path":"/download/2.12.0/composer.phar"}],
            "2":[
                {"version":"2.9.8","path":"/download/2.9.8/composer.phar"},
                {"version":"2.10.1","path":"/download/2.10.1/composer.phar"},
                {"version":"2.11.0","path":"https://example.invalid/composer.phar"},
                {"version":"2.12.0-RC1","path":"/download/2.12.0-RC1/composer.phar"},
                {"version":"2.13.0","path":"/download/2.13.0/composer.phar","eol":true},
                {"version":"3.0.0","path":"/download/3.0.0/composer.phar"}
            ]
        }"#;
        assert_eq!(select_release(feed).unwrap(), "2.10.1");
        assert!(select_release(r#"{"2":[]}"#).is_err());
        for v in [
            "2.0",
            "2.0.1.0",
            "2.01.2",
            "2.+1.2",
            "2.2.3/../../file",
            "3.1.0",
        ] {
            assert!(rank(v).is_none(), "{v}");
        }
    }

    #[test]
    fn inspection_and_immediate_cancellation_have_no_side_effects() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        assert_eq!(installed(home).unwrap(), None);
        assert_eq!(install(home, &mut |_, _| false).unwrap_err(), CANCELLED);
        assert!(!home.join("runtimes").exists());
    }

    #[test]
    fn a_checksum_and_version_string_alone_cannot_authorize_a_phar() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let dir = directory(home, true).unwrap().unwrap();
        let bytes = b"<?php\npublic const VERSION = '2.10.0';\n";
        fs::write(phar(home), bytes).unwrap();
        assert!(installed(home).is_err());
        let receipt = dir.join(format!("{}.sig", digest(bytes)));
        fs::write(receipt, [0; 512]).unwrap();
        assert!(installed(home).is_err());
        assert_eq!(fs::read(phar(home)).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[test]
    fn refuse_a_redirected_runtime_directory_before_creating_children() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), home.path().join("runtimes")).unwrap();
        assert!(directory(home.path(), true).is_err());
        assert!(!outside.path().join("composer").exists());
    }

    #[test]
    #[ignore = "downloads signed Composer releases from getcomposer.org"]
    fn live_composer_install_verify_and_repair() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let mut progress = Vec::new();
        let version = install(home, &mut |n, total| {
            progress.push((n, total));
            true
        })
        .unwrap();
        assert_eq!(installed(home).unwrap(), Some(version.clone()));
        let file = phar(home);
        let original = fs::read(&file).unwrap();
        let size = original.len() as u64;
        assert_eq!(progress.last(), Some(&(size, size)));
        // A modified PHAR still fails even if the receipt is copied over.
        let signature = |bytes: &[u8]| {
            file.parent()
                .unwrap()
                .join(format!("{}.sig", digest(bytes)))
        };
        let mut altered = original.clone();
        altered[0] ^= 1;
        fs::copy(signature(&original), signature(&altered)).unwrap();
        fs::write(&file, &altered).unwrap();
        assert!(installed(home).is_err());
        assert_eq!(install(home, &mut |_, _| true).unwrap(), version);
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(installed(home).unwrap(), Some(version));
    }

    #[test]
    #[ignore = "downloads two signed Composer versions from getcomposer.org without executing them"]
    fn live_composer_cancel_upgrade_and_refuse_downgrade() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let earlier = "2.11.3".to_owned();
        let current = latest().unwrap();
        assert!(rank(&current) > rank(&earlier));
        install_version(home, earlier.clone(), &mut |_, _| true).unwrap();
        let cancelled = install_version(home, current.clone(), &mut |n, total| {
            total == 0 || n < total
        });
        assert_eq!(cancelled.unwrap_err(), CANCELLED);
        assert_eq!(installed(home).unwrap(), Some(earlier.clone()));
        install_version(home, current.clone(), &mut |_, _| true).unwrap();
        assert_eq!(installed(home).unwrap(), Some(current.clone()));
        let actual = install_version(home, earlier, &mut |_, _| panic!("unexpected downgrade"));
        assert_eq!(actual.unwrap(), current);
    }
}
