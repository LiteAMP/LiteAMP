//! Only compiled for the isolated native desktop test, never for packages.
use super::{worker, Result};
use std::{
    env, fs,
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tauri::{webview::PageLoadEvent, AppHandle, Builder, Context, Manager, Wry};

// Elapsed times share one monotonic origin. Loading the page and opening
// the workspace may overlap, so these are checkpoints, not additive costs.
static ENTRY: OnceLock<Instant> = OnceLock::new();
static BUILT: OnceLock<u128> = OnceLock::new();
static WINDOW_START: OnceLock<u128> = OnceLock::new();
static WINDOW: OnceLock<u128> = OnceLock::new();
static WORKSPACE_START: OnceLock<u128> = OnceLock::new();
static WORKSPACE: OnceLock<u128> = OnceLock::new();
static PAGE: OnceLock<u128> = OnceLock::new();

pub fn start() {
    ENTRY.get_or_init(Instant::now);
}

fn elapsed_ms() -> u128 {
    ENTRY.get().unwrap().elapsed().as_millis()
}

pub fn app_built() {
    BUILT.get_or_init(elapsed_ms);
}

pub fn start_workspace() -> PathBuf {
    WORKSPACE_START.get_or_init(elapsed_ms);
    directory().join("workspace")
}

pub fn workspace_opened() {
    WORKSPACE.get_or_init(elapsed_ms);
}

pub fn window_start() {
    WINDOW_START.get_or_init(elapsed_ms);
}

pub fn window_created() {
    WINDOW.get_or_init(elapsed_ms);
}

pub fn check_tray_launch(app: &AppHandle, visible: bool) {
    if env::var("LITEAMP_TEST_TRAY").as_deref() != Ok("1") {
        return;
    }
    let dir = directory();
    let pid = std::process::id();
    if visible {
        assert!(
            app.tray_by_id("liteamp").is_none(),
            "Ignored start-in-tray preference"
        );
        fs::create_dir(dir.join(format!("fallback-{pid}"))).unwrap();
        return;
    }
    assert!(app.tray_by_id("liteamp").is_some() && app.webview_windows().is_empty());
    fs::create_dir(dir.join(format!("tray-{pid}"))).unwrap();
    let handle = app.clone();
    std::thread::spawn(move || {
        let open = dir.join(format!("open-{pid}"));
        for _ in 0..600 {
            if open.is_dir() {
                if !handle.webview_windows().is_empty() {
                    handle.exit(1);
                    return;
                }
                crate::tray::request_dashboard(&handle, "settings");
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        handle.exit(1);
    });
}

fn directory() -> PathBuf {
    let dir = PathBuf::from(env::var_os("LITEAMP_TEST_DIR").expect("Run npm run native:test"));
    assert!(
        dir.is_absolute()
            && dir.is_dir()
            && dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("liteamp-native-"),
        "Missing native test workspace"
    );
    dir
}

pub fn configure(builder: Builder<Wry>, mut context: Context<Wry>) -> (Builder<Wry>, Context<Wry>) {
    // Isolate the single-instance lock and WebView from the installed app.
    directory();
    context.config_mut().identifier = "dev.liteamp.nativetest".into();
    #[cfg(target_os = "macos")]
    for window in &mut context.config_mut().app.windows {
        window.profile_identifier = Some(*b"LiteAMPNativeCI1");
    }
    let builder = builder.on_page_load(|view, page| {
        if view.label() == "main" && page.event() == PageLoadEvent::Finished {
            PAGE.get_or_init(elapsed_ms);
            view.eval(include_str!("native_test.js"))
                .expect("Run native dashboard test");
        }
    });
    (builder, context)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTiming {
    opened_settings: bool,
    snapshot_request_ms: Option<u64>,
    snapshot_response_ms: Option<u64>,
    dashboard_dom_ms: Option<u64>,
    probe_start_ms: u64,
    probe_end_ms: u64,
}

#[tauri::command]
pub async fn native_stage(
    app: AppHandle,
    stage: String,
    timing: Option<BrowserTiming>,
) -> Result<()> {
    if stage == "quit-edited" {
        // Exercise the native tray/OS quit path without saving the test draft.
        if !app
            .state::<super::Engine>()
            .settings_edited
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("Dashboard did not flag unsaved settings.".into());
        }
        super::request_quit(app);
        return Ok(());
    }
    if !matches!(
        stage.as_str(),
        "ready"
            | "passed"
            | "dashboard"
            | "projects"
            | "settings"
            | "overview"
            | "details"
            | "logs"
            | "about"
    ) {
        return Err("Unknown test stage".into());
    }
    let dir = directory();
    let pid = std::process::id();
    // Atomic, PID-specific markers also work in a Windows GUI process with no console.
    fs::create_dir(dir.join(format!("{stage}-{pid}"))).map_err(|e| e.to_string())?;
    if stage == "ready" {
        let rendered = elapsed_ms();
        let timing = timing.ok_or("Missing browser timings")?;
        if timing.opened_settings != dir.join(format!("tray-{pid}")).is_dir() {
            return Err("Did not open the requested tray destination".into());
        }
        worker(move || {
            let checkpoints = serde_json::json!({
                "appBuiltMs": BUILT.get(),
                "windowStartMs": WINDOW_START.get(),
                "setupMs": WINDOW.get(),
                "workspaceStartMs": WORKSPACE_START.get(),
                "workspaceOpenMs": WORKSPACE.get(),
                "pageLoadedMs": PAGE.get(),
                "renderedMs": rendered,
                "snapshotRequestMs": timing.snapshot_request_ms,
                "snapshotResponseMs": timing.snapshot_response_ms,
                "dashboardDomMs": timing.dashboard_dom_ms,
                "probeStartMs": timing.probe_start_ms,
                "probeEndMs": timing.probe_end_ms,
            });
            fs::write(dir.join(format!("timing-{pid}")), checkpoints.to_string())
                .map_err(|e| e.to_string())?;
            let resume = dir.join(format!("resume-{pid}"));
            for _ in 0..600 {
                if resume.is_dir() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err("Memory sampling timed out".into())
        })
        .await?;
    }
    Ok(())
}
