//! Optional, workspace-local Xdebug downloads for thread-safe Windows x64 PHP.
//! Only expose a binary whose Zend API, thread model and compiler all match.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const VERSION: &str = "3.5.3";

struct Binary {
    filename: String,
    size: u64,
    sha256: &'static str,
}

// Publisher SHA-256 values from https://xdebug.org/download, checked against
// each DLL together with its embedded Zend Extension Build string. The caller
// also checks PHP's architecture, which isn't encoded in that string.
fn binary(version: &str, build: &str) -> Option<Binary> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return None;
    }
    let (compiler, size, sha256) = match (version, build) {
        ("8.2", "API420220829,TS,VS16") => (
            "vs16",
            372736,
            "56a62ebd342a143ced245f30de375f5b907ba50efaacf42801a5dd280006e127",
        ),
        ("8.3", "API420230831,TS,VS16") => (
            "vs16",
            372736,
            "c178f05068a6f0cef4a37eaca6003a56120004bf4ac20db6ff20f6f1ce0b439e",
        ),
        ("8.4", "API420240924,TS,VS17") => (
            "vs17",
            375808,
            "b9c79caec87f2b289df4b7bfa64b64f01c97956c9ac7ddb936302b79aec65cda",
        ),
        ("8.5", "API420250925,TS,VS17") => (
            "vs17",
            375808,
            "c75623ba050ddef734ba28a957e92df9ce5b8dfdb1a0569e5071bd6b68a12292",
        ),
        _ => return None,
    };
    Some(Binary {
        filename: format!("php_xdebug-{VERSION}-{version}-ts-{compiler}-x86_64.dll"),
        size,
        sha256,
    })
}

impl Binary {
    fn verified(&self, path: &Path) -> bool {
        let Ok(metadata) = fs::symlink_metadata(path) else {
            return false;
        };
        if !metadata.is_file() || metadata.len() != self.size {
            return false;
        }
        let Ok(file) = fs::File::open(path) else {
            return false;
        };
        let mut digest = Sha256::new();
        io::copy(&mut file.take(self.size + 1), &mut digest).ok() == Some(self.size)
            && format!("{:x}", digest.finalize()) == self.sha256
    }
}

fn directory(home: &Path, create: bool) -> Result<PathBuf, String> {
    if !home.is_absolute() {
        return Err("Choose an absolute LiteAMP workspace path.".into());
    }
    let root = home.canonicalize().map_err(|e| e.to_string())?;
    let mut dir = home.to_path_buf();
    for part in ["runtimes", "xdebug"] {
        dir.push(part);
        if create {
            crate::config::private_dir(&dir)?;
        }
        if !dir
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(&root)
        {
            return Err("Keep the Xdebug directory inside this workspace.".into());
        }
    }
    Ok(dir)
}

pub(crate) fn available(version: &str, build: &str) -> Option<&'static str> {
    binary(version, build).map(|_| VERSION)
}

pub(crate) fn path(home: &Path, version: &str, build: &str) -> Option<PathBuf> {
    let dll = binary(version, build)?;
    let target = directory(home, false).ok()?.join(&dll.filename);
    dll.verified(&target).then_some(target)
}

pub(crate) fn install(home: &Path, version: &str, build: &str) -> Result<(), String> {
    let dll =
        binary(version, build).ok_or("No verified Xdebug download matches this PHP build.")?;
    let dir = directory(home, true)?;
    let target = dir.join(&dll.filename);
    if dll.verified(&target) {
        return Ok(());
    }
    let stage = tempfile::NamedTempFile::new_in(&dir)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let url = format!("https://xdebug.org/files/{}", dll.filename);
    let started = Instant::now();
    crate::packages::download_file(&url, dll.size, &stage, |_| {
        if started.elapsed() > Duration::from_secs(60) {
            return Err("Xdebug download timed out. Try again.".into());
        }
        Ok(())
    })?;
    if !dll.verified(&stage) {
        return Err("Xdebug failed its size or SHA-256 check. Nothing was installed.".into());
    }
    stage
        .persist(target)
        .map_err(|e| format!("Cannot install Xdebug. {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILDS: [(&str, &str); 4] = [
        ("8.2", "API420220829,TS,VS16"),
        ("8.3", "API420230831,TS,VS16"),
        ("8.4", "API420240924,TS,VS17"),
        ("8.5", "API420250925,TS,VS17"),
    ];

    #[test]
    fn lists_only_matching_windows_builds_without_creating_a_runtime_directory() {
        let home = tempfile::tempdir().unwrap();
        for (php, build) in BUILDS {
            let expected = cfg!(all(windows, target_arch = "x86_64")).then_some(VERSION);
            assert_eq!(available(php, build), expected);
            assert!(path(home.path(), php, build).is_none());
        }
        assert!(!home.path().join("runtimes").exists());
    }

    #[test]
    fn rejects_incompatible_or_unlisted_php_builds_before_downloading() {
        let home = tempfile::tempdir().unwrap();
        for (php, build) in [
            ("8.6", "API420261112,TS,VS18"),
            ("8.4", "API420250925,TS,VS17"),
            ("8.5", "API420250925,NTS,VS17"),
            ("8.5", "API420250925,TS,VS16"),
            ("8.5/../8.5", "API420250925,TS,VS17"),
        ] {
            assert!(available(php, build).is_none());
            assert!(path(home.path(), php, build).is_none());
            assert!(install(home.path(), php, build).is_err());
        }
        assert!(!home.path().join("runtimes").exists());
    }

    #[test]
    fn rejects_truncated_or_modified_dlls() {
        let home = tempfile::tempdir().unwrap();
        let dll = Binary {
            filename: "test.dll".into(),
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let target = home.path().join(&dll.filename);
        assert!(!dll.verified(&target));
        fs::write(&target, "abc").unwrap();
        assert!(dll.verified(&target));
        for bytes in ["ab", "abd", "abcd"] {
            fs::write(&target, bytes).unwrap();
            assert!(!dll.verified(&target));
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "downloads stable Windows x64 TS DLLs from xdebug.org"]
    fn live_xdebug_builds() {
        let home = tempfile::tempdir().unwrap();
        for (php, build) in BUILDS {
            assert_eq!(available(php, build), Some(VERSION));
            install(home.path(), php, build).unwrap();
            let dll = path(home.path(), php, build).unwrap();
            assert!(fs::read(&dll)
                .unwrap()
                .windows(build.len())
                .any(|s| s == build.as_bytes()));
            fs::write(&dll, "damaged").unwrap();
            assert!(path(home.path(), php, build).is_none());
        }
    }
}
