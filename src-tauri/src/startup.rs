//! Register only the desktop executable at sign-in. The workspace decides
//! whether to start services and show the dashboard on each fresh launch.
use super::{worker, Engine, Result, Workspace};
use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};
use liteamp_engine::LaunchPreferences;
use std::{
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Mutex},
};
use tauri::{AppHandle, Manager};

fn show_on_launch(launch: LaunchPreferences, tray_available: bool) -> bool {
    !launch.start_in_tray || !tray_available
}

pub fn open_workspace(app: &AppHandle, mut workspace: Workspace) -> tauri::Result<()> {
    let main = app
        .get_webview_window("main")
        .ok_or(tauri::Error::WindowNotFound)?;
    let launch = workspace.launch_preferences();
    let visible = show_on_launch(launch, workspace.tray);

    if launch.start_services {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            // Retain a usable workspace on e.g. a port conflict. Publishing
            // the result also wakes queued commands if the worker panicked.
            let result = worker(move || {
                let failed = workspace.start_on_launch().is_err();
                Ok((workspace, failed))
            })
            .await;
            let failed = result.as_ref().map_or(true, |(_, failed)| *failed);
            let state = handle.state::<Engine>();
            let _ = state
                .ready
                .set(result.map(|(workspace, _)| Mutex::new(workspace)));
            if failed && !visible && !state.quitting.load(Ordering::Acquire) {
                // The first snapshot contains the explanation. This works
                // even when the webview hasn't installed its listeners yet.
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        });
    } else {
        let _ = app.state::<Engine>().ready.set(Ok(Mutex::new(workspace)));
    }
    // The main window is constructed hidden to avoid flashing the dashboard.
    // Never hide it here, since a second launch may already have revealed it.
    if visible {
        main.show()?;
        let _ = main.set_focus();
    }
    Ok(())
}

fn executable(_app: &AppHandle) -> Result<PathBuf> {
    // AppImage executables run from temporary mounts. Register the original file.
    #[cfg(target_os = "linux")]
    {
        if let Some(image) = _app.env().appimage {
            return Ok(image.into());
        }
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

fn launcher(path: &Path) -> Result<AutoLaunch> {
    let path = path
        .to_str()
        .filter(|s| path.is_absolute() && path.is_file() && !s.chars().any(char::is_control))
        .ok_or("LiteAMP needs a valid, absolute application path to launch at sign-in.")?;
    AutoLaunchBuilder::new()
        .set_app_name("LiteAMP")
        .set_app_path(path)
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|e| format!("Could not prepare the launch setting. {e}"))
}

fn read(launch: &AutoLaunch) -> Result<bool> {
    launch
        .is_enabled()
        .map_err(|e| format!("Could not read the launch setting. {e}"))
}

#[tauri::command]
pub async fn startup_enabled(app: AppHandle) -> Result<bool> {
    worker(move || read(&launcher(&executable(&app)?)?)).await
}

#[tauri::command]
pub async fn set_startup(app: AppHandle, enabled: bool) -> Result<bool> {
    worker(move || {
        let launch = launcher(&executable(&app)?)?;
        if enabled {
            launch.enable()
        } else {
            launch.disable()
        }
        .map_err(|e| format!("Could not change launch at sign-in. {e}"))?;
        let state = read(&launch)?;
        if state != enabled {
            return Err("The operating system did not apply this change. Review your login items or startup apps.".into());
        }
        Ok(state)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_only_stays_hidden_after_tray_registration_and_opt_in() {
        for start_services in [false, true] {
            let mut launch = LaunchPreferences {
                start_services,
                start_in_tray: false,
                close_to_tray: true,
            };
            assert!(show_on_launch(launch, true));
            assert!(show_on_launch(launch, false));
            launch.start_in_tray = true;
            assert!(show_on_launch(launch, false));
            assert!(!show_on_launch(launch, true));
        }
    }

    #[test]
    fn close_behavior_is_independent_of_launch_and_works_before_startup_finishes() {
        let state = Engine::default();
        assert!(!state.closes_to_tray());
        let mut launch = LaunchPreferences {
            start_services: true,
            start_in_tray: true,
            close_to_tray: false,
        };
        state.sync_window_behavior(launch, true);
        assert!(!state.closes_to_tray());
        launch.close_to_tray = true;
        state.sync_window_behavior(launch, false);
        assert!(!state.closes_to_tray());
        state.sync_window_behavior(launch, true);
        assert!(state.closes_to_tray());
        assert!(state.ready.get().is_none());
        state.sync_window_behavior(LaunchPreferences::default(), true);
        assert!(!state.closes_to_tray());
    }

    #[test]
    fn sign_in_registration_targets_only_liteamp_without_launch_arguments() {
        let path = std::env::current_exe().unwrap();
        let launch = launcher(&path).unwrap();
        assert_eq!(launch.get_app_name(), "LiteAMP");
        assert_eq!(Path::new(launch.get_app_path()), path);
        assert!(launch.get_args().is_empty());
        assert!(launcher(Path::new("liteamp")).is_err());
    }
}
