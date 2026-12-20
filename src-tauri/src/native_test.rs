//! Only compiled for the isolated native desktop test, never for packages.
use super::{worker, Result};
use std::{
    env, fs,
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tauri::{webview::PageLoadEvent, Builder, Context, Wry};

// Elapsed times share one monotonic origin. Loading the page and opening
// the workspace may overlap, so these are checkpoints, not additive costs.
static ENTRY: OnceLock<Instant> = OnceLock::new();
static BUILT: OnceLock<u128> = OnceLock::new();
static SETUP: OnceLock<u128> = OnceLock::new();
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
    SETUP.get_or_init(elapsed_ms);
    directory().join("workspace")
}

pub fn workspace_opened() {
    WORKSPACE.get_or_init(elapsed_ms);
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

#[tauri::command]
pub async fn native_stage(stage: String) -> Result<()> {
    if !matches!(
        stage.as_str(),
        "ready" | "passed" | "dashboard" | "projects" | "settings" | "overview"
    ) {
        return Err("Unknown test stage".into());
    }
    let dir = directory();
    let pid = std::process::id();
    // Atomic, PID-specific markers also work in a Windows GUI process with no console.
    fs::create_dir(dir.join(format!("{stage}-{pid}"))).map_err(|e| e.to_string())?;
    if stage == "ready" {
        let rendered = elapsed_ms();
        worker(move || {
            let checkpoints = serde_json::json!({
                "appBuiltMs": BUILT.get(),
                "setupMs": SETUP.get(),
                "workspaceOpenMs": WORKSPACE.get(),
                "pageLoadedMs": PAGE.get(),
                "renderedMs": rendered,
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
