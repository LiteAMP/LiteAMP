//! Published GitHub releases are the discovery index. Only the installed
//! app's Tauri signing key can authorize the downloaded installer and version.
use super::{composer, worker, Engine, Result};
use reqwest::{redirect::Policy, Client};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    sync::{atomic::Ordering, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::oneshot;

const API: &str = "https://api.github.com/repos/LiteAMP/LiteAMP/releases?per_page=50";
const DOWNLOADS: &str = "https://github.com/LiteAMP/LiteAMP/releases/download";
const MAX_SIZE: u64 = 256 * 1024 * 1024;
const CANCELLED: &str = "Update cancelled.";
const STALE: &str = "This release has changed. Check for updates again.";
const INVALID: &str = "The update metadata is invalid. No files were installed.";

fn platform() -> Result<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok(("windows-x86_64", "windows-x64-setup.exe")),
        ("macos", "aarch64") => Ok(("darwin-aarch64", "macos-arm64.app.tar.gz")),
        ("linux", "x86_64") => Ok(("linux-x86_64", "linux-amd64.deb")),
        _ => Err("In-app updates aren't available for this platform.".into()),
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    state: String,
}

#[derive(Debug, Serialize)]
pub(super) struct Offer {
    version: String,
    size: u64,
}

fn file_name(version: &str, suffix: &str) -> String {
    format!("LiteAMP-{version}-{suffix}")
}

fn eligible(current: &Version, release: &Release) -> Option<Version> {
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    if release.draft
        || release.prerelease == version.pre.is_empty()
        || !version.build.is_empty()
        || version <= *current
    {
        return None;
    }
    if release.prerelease {
        // Beta builds follow the RC channel too. Once promoted, never
        // offer a beta from a later series to RC or stable users.
        let (channel, number) = version.pre.as_str().split_once('.')?;
        let allowed = match channel {
            "beta" => current.pre.starts_with("beta."),
            "rc" => current.pre.starts_with("beta.") || current.pre.starts_with("rc."),
            _ => false,
        };
        if !allowed || number.parse::<u64>().ok()? == 0 {
            return None;
        }
    }
    Some(version)
}

fn select(current: &Version, releases: Vec<Release>, suffix: &str) -> Result<Option<Offer>> {
    // Skip unsigned releases from before updater support. A missing platform
    // on the newest signed release is an error, never silently downgrade.
    let Some((v, release)) = releases
        .into_iter()
        .filter(|r| {
            r.assets
                .iter()
                .any(|a| a.name == "latest.json" && a.state == "uploaded")
        })
        .filter_map(|r| eligible(current, &r).map(|v| (v, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
    else {
        return Ok(None);
    };
    let version = v.to_string();
    let expected = file_name(&version, suffix);
    let size = release
        .assets
        .iter()
        .find(|a| a.name == expected && a.state == "uploaded" && (1..=MAX_SIZE).contains(&a.size))
        .ok_or("The latest release has no complete installer for this platform.")?
        .size;
    Ok(Some(Offer { version, size }))
}

fn client() -> Result<Client> {
    Client::builder()
        .user_agent(concat!("LiteAMP/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .redirect(Policy::limited(5))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "Cannot initialize the update connection.".into())
}

async fn fetch(
    client: &Client,
    url: &str,
    limit: u64,
    mut progress: impl FnMut(u64),
) -> Result<Vec<u8>> {
    let timeout = if limit > 4 * 1024 * 1024 { 300 } else { 30 };
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(timeout))
        .send()
        .await
        .map_err(|_| "Couldn't reach GitHub. Check the network connection and retry.")?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub returned {}. Try again later.",
            response.status()
        ));
    }
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(INVALID.into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The update download was interrupted.")?
    {
        if (body.len() + chunk.len()) as u64 > limit {
            return Err(INVALID.into());
        }
        body.extend_from_slice(&chunk);
        progress(body.len() as u64);
    }
    Ok(body)
}

async fn discover(client: &Client) -> Result<Option<Offer>> {
    let (_, suffix) = platform()?;
    let version = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|_| INVALID)?;
    let data = fetch(client, API, 4 * 1024 * 1024, |_| {}).await?;
    let releases = serde_json::from_slice(&data).map_err(|_| INVALID)?;
    select(&version, releases, suffix)
}

#[tauri::command]
pub(super) async fn check_app_update() -> Result<Option<Offer>> {
    if cfg!(feature = "native-test") {
        return Ok(None);
    }
    discover(&client()?).await
}

#[derive(Clone, Serialize)]
struct Progress {
    phase: &'static str,
    received: u64,
    total: u64,
}

fn notify(app: &AppHandle, phase: &'static str, received: u64, total: u64) {
    let _ = app.emit_to(
        "main",
        "update-progress",
        Progress {
            phase,
            received,
            total,
        },
    );
}

fn manifest_entry(
    manifest: &[u8],
    version: &str,
    target: &str,
    expected_url: &str,
) -> Result<serde_json::Value> {
    let json: serde_json::Value = serde_json::from_slice(manifest).map_err(|_| INVALID)?;
    let entry = &json["platforms"][target];
    if json["version"].as_str() != Some(version)
        || entry["url"].as_str() != Some(expected_url)
        || !entry["signature"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
    {
        return Err(INVALID.into());
    }
    // Pass only the expected platform to Tauri, not alternative installer
    // URLs from a remote manifest.
    Ok(serde_json::json!({
        "version": version, "url": expected_url, "signature": entry["signature"]
    }))
}

async fn download(app: &AppHandle, expected: &str) -> Result<(Update, Vec<u8>)> {
    // Do not let the updater interpret a development directory as an app
    // bundle or treat a Debian package as an AppImage.
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe().map_err(|_| INVALID)?;
        if !exe.parent().is_some_and(|dir| {
            dir.ends_with("Contents/MacOS")
                && dir
                    .parent()
                    .and_then(std::path::Path::parent)
                    .is_some_and(|bundle| bundle.extension().is_some_and(|ext| ext == "app"))
        }) {
            return Err("Run the installed LiteAMP.app to update it.".into());
        }
    }
    #[cfg(target_os = "linux")]
    if !matches!(
        tauri::utils::platform::bundle_type(),
        Some(tauri::utils::config::BundleType::Deb)
    ) {
        return Err("Run the installed Debian package to update LiteAMP.".into());
    }
    let client = client()?;
    let (target, suffix) = platform()?;
    let offer = discover(&client)
        .await?
        .filter(|o| o.version == expected)
        .ok_or(STALE)?;
    let base = format!("{DOWNLOADS}/v{}", offer.version);
    let endpoint = format!("{base}/latest.json");
    let url = format!("{base}/{}", file_name(&offer.version, suffix));
    let bytes = fetch(&client, &endpoint, 65536, |_| {}).await?;
    let metadata = manifest_entry(&bytes, &offer.version, target, &url)?;
    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint.parse().map_err(|_| INVALID)?])
        .and_then(|b| b.build())
        .map_err(|e| format!("Cannot prepare the installer. {e}"))?;
    let update = updater
        .restore_update(metadata)
        .map_err(|_| INVALID)?
        .ok_or(STALE)?;
    notify(app, "download", 0, offer.size);
    let mut last = Instant::now();
    let bytes = fetch(&client, &url, offer.size, |n| {
        if last.elapsed() >= Duration::from_millis(100) || n == offer.size {
            notify(app, "download", n, offer.size);
            last = Instant::now();
        }
    })
    .await?;
    if bytes.len() as u64 != offer.size {
        return Err("The installer download is incomplete. Retry the update.".into());
    }
    notify(app, "verify", offer.size, offer.size);
    // restore_update requires a signed version. Verify before stopping even
    // one service. Tauri checks the same bytes again at the installation gate.
    update.verify(&bytes).map_err(|_| {
        "LiteAMP could not verify the release signature or version. Nothing was installed."
    })?;
    Ok((update, bytes))
}

#[cfg(test)]
mod tests;

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Downloading(oneshot::Sender<()>),
    Cancelling,
}

#[derive(Default)]
pub(super) struct Session(Mutex<Phase>);

impl Session {
    fn begin(&self) -> Result<oneshot::Receiver<()>> {
        let mut job = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*job, Phase::Idle) {
            return Err("Another update is already in progress.".into());
        }
        let (tx, rx) = oneshot::channel();
        *job = Phase::Downloading(tx);
        Ok(rx)
    }

    pub(super) fn cancel(&self) -> bool {
        let mut job = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*job, Phase::Downloading(_)) {
            return false;
        }
        if let Phase::Downloading(tx) = std::mem::replace(&mut *job, Phase::Cancelling) {
            let _ = tx.send(());
        }
        true
    }
}

#[tauri::command]
pub(super) fn cancel_app_update(app: AppHandle) -> Result<()> {
    app.state::<Session>()
        .cancel()
        .then_some(())
        .ok_or_else(|| "The download has already finished.".into())
}

#[tauri::command]
pub(super) async fn install_app_update(app: AppHandle, version: String) -> Result<()> {
    let state = app.state::<Engine>();
    if state.quitting.load(Ordering::Acquire) || app.state::<composer::Jobs>().busy() {
        return Err("Wait for Composer to finish and keep LiteAMP open.".into());
    }
    let session = app.state::<Session>();
    let cancel = session.begin()?;
    let download = tokio::select! {
        biased;
        _ = cancel => Err(CANCELLED.into()),
        result = download(&app, &version) => result,
    };
    let (update, bytes) = {
        let mut active = session.0.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(std::mem::take(&mut *active), Phase::Cancelling) {
            return Err(CANCELLED.into());
        }
        let update = download?;
        if state.quitting.swap(true, Ordering::AcqRel) {
            return Err("LiteAMP is already shutting down.".into());
        }
        update
    };
    let handle = app.clone();
    let result = worker(move || {
        if handle.state::<composer::Jobs>().busy() {
            return Err("Wait for Composer to finish before installing the update.".into());
        }
        let engine = handle.state::<Engine>();
        let mut workspace = engine
            .ready
            .wait()
            .as_ref()
            .map_err(Clone::clone)?
            .lock()
            .map_err(|_| "The workspace is unavailable.")?;
        notify(&handle, "install", bytes.len() as u64, bytes.len() as u64);
        workspace.install_app_update(|| {
            update
                .install(&bytes)
                .map_err(|e| format!("Could not install the LiteAMP update. {e}"))
        })
    })
    .await;
    if let Err(e) = result {
        state.quitting.store(false, Ordering::Release);
        let _ = app.emit("liteamp", "changed");
        return Err(e);
    }
    app.request_restart();
    Ok(())
}
