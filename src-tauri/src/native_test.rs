//! Only compiled for the isolated native desktop test, never for packages.
use super::{worker, Result};
use std::{env, fs, path::PathBuf, time::Duration};
use tauri::{webview::PageLoadEvent, Builder, Context, Wry};

pub fn directory() -> PathBuf {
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
    let builder = builder.on_page_load(|view, page| {
        if view.label() == "main" && page.event() == PageLoadEvent::Finished {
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
        worker(move || {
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
