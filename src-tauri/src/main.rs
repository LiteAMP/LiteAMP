#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod startup;
mod tray;

use liteamp_engine::{
    mail::{MailMessage, MailSummary},
    suggested_root, write_atomic, Action, Catalog, CreateTemplate, Credentials, LaunchPreferences,
    Manager as Workspace, Project, RuntimePackage, SecurityInfo, ServiceId, Settings, Snapshot,
    TemplateCatalog,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Result<T> = std::result::Result<T, String>;
// Publish the workspace only after its single launch attempt. Snapshots and
// Stop/Quit cannot overtake a queued start, even if a webview loads instantly.
#[derive(Default)]
struct Engine {
    ready: OnceLock<Result<Mutex<Workspace>>>,
    quitting: AtomicBool,
    // The main event loop must handle Close even while startup or a service
    // operation owns the workspace. Only publish successfully saved changes.
    close_to_tray: AtomicBool,
}
impl Engine {
    fn sync_window_behavior(&self, launch: LaunchPreferences, tray_available: bool) {
        self.close_to_tray
            .store(launch.close_to_tray && tray_available, Ordering::Release);
    }

    fn closes_to_tray(&self) -> bool {
        self.close_to_tray.load(Ordering::Acquire)
    }
}
type Releases = Mutex<Catalog>;
#[derive(Default)]
struct CancelInstall(AtomicBool);
#[derive(Default)]
struct CancelTemplate(AtomicBool);

async fn worker<T: Send + 'static>(task: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| format!("Background operation failed. {e}"))?
}
fn with_workspace<T>(app: &AppHandle, f: impl FnOnce(&mut Workspace) -> Result<T>) -> Result<T> {
    let state = app.state::<Engine>();
    // All callers run on workers. The native event loop stays responsive.
    let mut engine = state
        .ready
        .wait()
        .as_ref()
        .map_err(Clone::clone)?
        .lock()
        .map_err(|_| "The workspace is unavailable. Restart LiteAMP.")?;
    if state.quitting.load(Ordering::Acquire) {
        return Err("LiteAMP is shutting down.".into());
    }
    f(&mut engine)
}
async fn change(
    app: AppHandle,
    task: impl FnOnce(&mut Workspace) -> Result<()> + Send + 'static,
) -> Result<Snapshot> {
    let handle = app.clone();
    let _ = app.emit("liteamp", "busy");
    let result = worker(move || {
        with_workspace(&handle, |w| {
            task(w)?;
            Ok(w.snapshot())
        })
    })
    .await;
    let _ = app.emit("liteamp", "changed");
    result
}
#[tauri::command]
async fn snapshot(app: AppHandle) -> Result<Snapshot> {
    worker(move || with_workspace(&app, |w| Ok(w.snapshot()))).await
}
#[tauri::command]
async fn control(
    app: AppHandle,
    action: Action,
    service: Option<ServiceId>,
    port: Option<u16>,
) -> Result<Snapshot> {
    change(app, move |w| w.control(action, service, port)).await
}
#[tauri::command]
async fn save_project(app: AppHandle, project: Project) -> Result<Snapshot> {
    change(app, move |w| w.save_project(project)).await
}
#[tauri::command]
async fn remove_project(app: AppHandle, id: String) -> Result<Snapshot> {
    change(app, move |w| w.remove(id)).await
}
#[tauri::command]
async fn select_project(app: AppHandle, id: String) -> Result<Snapshot> {
    change(app, move |w| w.select(id)).await
}
#[tauri::command]
async fn save_settings(app: AppHandle, settings: Settings) -> Result<Snapshot> {
    change(app, move |w| w.save_settings(settings)).await
}
#[tauri::command]
async fn save_launch(app: AppHandle, launch: LaunchPreferences) -> Result<Snapshot> {
    let handle = app.clone();
    change(app, move |w| {
        w.save_launch(launch)?;
        handle
            .state::<Engine>()
            .sync_window_behavior(launch, w.tray);
        Ok(())
    })
    .await
}
#[tauri::command]
fn runtime_defaults() -> Settings {
    Settings::default()
}

#[derive(serde::Serialize)]
struct AppInfo {
    version: &'static str,
    arch: &'static str,
    repository: &'static str,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        arch: std::env::consts::ARCH,
        repository: env!("CARGO_PKG_REPOSITORY"),
    }
}

#[tauri::command]
async fn open_repository(app: AppHandle) -> Result<()> {
    worker(move || {
        app.opener()
            .open_url(app_info().repository, None::<&str>)
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
async fn credentials(app: AppHandle, id: ServiceId) -> Result<Credentials> {
    worker(move || with_workspace(&app, |w| w.credentials(id))).await
}

fn catalog(app: &AppHandle) -> Result<Catalog> {
    app.state::<Releases>()
        .lock()
        .map(|c| c.clone())
        .map_err(|_| "Cannot read the runtime list.".into())
}
#[tauri::command]
async fn runtime_packages(app: AppHandle, check: bool) -> Result<Vec<RuntimePackage>> {
    worker(move || {
        let mut list = catalog(&app)?;
        if check {
            list.refresh();
            *app.state::<Releases>()
                .lock()
                .map_err(|_| "Cannot save the runtime list.")? = list.clone();
        }
        with_workspace(&app, |w| Ok(w.runtime_packages(&list)))
    })
    .await
}
#[tauri::command]
async fn install_package(app: AppHandle, id: ServiceId) -> Result<Snapshot> {
    let list = catalog(&app)?;
    app.state::<CancelInstall>()
        .0
        .store(false, Ordering::Release);
    change(app.clone(), move |w| {
        w.install_with_progress(&list, id, &|p| {
            let _ = app.emit("runtime-progress", p);
            !app.state::<CancelInstall>().0.load(Ordering::Acquire)
        })
    })
    .await
}
#[tauri::command]
fn cancel_install(app: AppHandle) {
    app.state::<CancelInstall>()
        .0
        .store(true, Ordering::Release);
}
#[tauri::command]
fn template_catalog(app: AppHandle) -> Result<TemplateCatalog> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    Ok(liteamp_engine::template_catalog(&home))
}
#[tauri::command]
async fn choose_parent(window: WebviewWindow) -> Result<Option<String>> {
    worker(move || {
        window
            .dialog()
            .file()
            .set_title("Choose where to create the project folder")
            .set_parent(&window)
            .blocking_pick_folder()
            .map(|p| {
                p.into_path()
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .map_err(|e| e.to_string())
            })
            .transpose()
    })
    .await
}
#[tauri::command]
async fn create_template(
    app: AppHandle,
    request: CreateTemplate,
    stop_first: bool,
) -> Result<Snapshot> {
    app.state::<CancelTemplate>()
        .0
        .store(false, Ordering::Release);
    change(app.clone(), move |w| {
        w.create_template(request, stop_first, &|ev| {
            let _ = app.emit("template-progress", ev);
            !app.state::<CancelTemplate>().0.load(Ordering::Acquire)
        })
    })
    .await
}
#[tauri::command]
fn cancel_template(app: AppHandle) {
    app.state::<CancelTemplate>()
        .0
        .store(true, Ordering::Release);
}
#[tauri::command]
async fn open_admin(app: AppHandle) -> Result<()> {
    worker(move || {
        let url = with_workspace(&app, |w| w.admin_url())?;
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
async fn open_site(app: AppHandle) -> Result<()> {
    worker(move || {
        let url = with_workspace(&app, |w| w.url())?;
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
async fn security_info(app: AppHandle) -> Result<SecurityInfo> {
    worker(move || with_workspace(&app, |w| w.security_info())).await
}
#[tauri::command]
async fn trust_authority(app: AppHandle, trust: bool, fingerprint: String) -> Result<SecurityInfo> {
    let handle = app.clone();
    let outcome =
        worker(move || with_workspace(&handle, |w| w.trust_authority(trust, &fingerprint))).await;
    let _ = app.emit("liteamp", "changed");
    outcome
}
#[tauri::command]
async fn map_domain(app: AppHandle, add: bool, project_id: String) -> Result<SecurityInfo> {
    let handle = app.clone();
    let outcome = worker(move || with_workspace(&handle, |w| w.map_domain(add, &project_id))).await;
    let _ = app.emit("liteamp", "changed");
    outcome
}
#[tauri::command]
async fn mail_list(app: AppHandle) -> Result<Vec<MailSummary>> {
    worker(move || with_workspace(&app, |w| Ok(w.mail_list()))).await
}
#[tauri::command]
async fn mail_read(app: AppHandle, id: String) -> Result<MailMessage> {
    worker(move || with_workspace(&app, |w| w.mail_read(&id))).await
}
#[tauri::command]
async fn mail_delete(
    app: AppHandle,
    project_id: String,
    id: Option<String>,
) -> Result<Vec<MailSummary>> {
    let handle = app.clone();
    let result =
        worker(move || with_workspace(&handle, |w| w.mail_delete(&project_id, id.as_deref())))
            .await?;
    let _ = app.emit("liteamp", "changed");
    Ok(result)
}
#[tauri::command]
async fn terminal(app: AppHandle) -> Result<()> {
    worker(move || with_workspace(&app, |w| w.terminal())).await
}
#[tauri::command]
async fn choose_root(window: WebviewWindow) -> Result<Option<String>> {
    worker(move || {
        window
            .dialog()
            .file()
            .set_title("Select the project or its public web folder")
            .set_parent(&window)
            .blocking_pick_folder()
            .map(|p| {
                p.into_path()
                    .map(|dir| suggested_root(&dir))
                    .map_err(|e| e.to_string())
            })
            .transpose()
    })
    .await
}
#[tauri::command]
async fn choose_binary(window: WebviewWindow) -> Result<Option<String>> {
    worker(move || {
        let dialog = window
            .dialog()
            .file()
            .set_title("Select a runtime executable")
            .set_parent(&window);
        #[cfg(windows)]
        let dialog = dialog.add_filter("Applications", &["exe"]);
        dialog
            .blocking_pick_file()
            .map(|p| {
                p.into_path()
                    .map(|f| f.to_string_lossy().into_owned())
                    .map_err(|e| e.to_string())
            })
            .transpose()
    })
    .await
}
#[tauri::command]
async fn reveal_log(app: AppHandle, id: ServiceId) -> Result<()> {
    worker(move || {
        let path = with_workspace(&app, |w| w.service_log(id))?;
        app.opener()
            .reveal_item_in_dir(path)
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
async fn export_logs(window: WebviewWindow, text: String) -> Result<()> {
    worker(move || {
        if let Some(file) = window
            .dialog()
            .file()
            .set_file_name("liteamp.log")
            .set_parent(&window)
            .blocking_save_file()
        {
            write_atomic(
                &file.into_path().map_err(|e| e.to_string())?,
                text.as_bytes(),
            )?;
        }
        Ok(())
    })
    .await
}
#[tauri::command]
async fn hide_window(window: WebviewWindow) -> Result<()> {
    if window.label() == "main" && window.app_handle().tray_by_id("liteamp").is_none() {
        return Err("The tray is unavailable. LiteAMP will stay open.".into());
    }
    window.hide().map_err(|e| e.to_string())
}
#[tauri::command]
async fn show_dashboard(app: AppHandle, page: String) -> Result<()> {
    tray::dashboard(&app, &page)
}
#[tauri::command]
async fn open_tray(app: AppHandle) -> Result<()> {
    worker(move || tray::show(&app)).await
}

#[tauri::command]
async fn quit(app: AppHandle) -> Result<()> {
    let state = app.state::<Engine>();
    if state.quitting.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let handle = app.clone();
    let stopped = worker(move || {
        let state = handle.state::<Engine>();
        if let Ok(engine) = state.ready.wait() {
            engine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .control(Action::Stop, None, None)?;
        }
        Ok(())
    })
    .await;
    if let Err(error) = stopped {
        state.quitting.store(false, Ordering::Release);
        let _ = app.emit("liteamp", "changed");
        return Err(error);
    }
    app.exit(0);
    Ok(())
}
fn request_quit(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = quit(app.clone()).await {
            let _ = tray::dashboard(&app, "logs");
            app.dialog()
                .message(e)
                .title("Unable to stop services")
                .show(|_| {});
        }
    });
}

fn main() {
    // A helper invocation never starts Tauri, loads a project, or runs any
    // application-configured binary with administrator permissions.
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--liteamp-host") => {
            let (Some(verb), Some(host), None) = (args.next(), args.next(), args.next()) else {
                std::process::exit(2)
            };
            std::process::exit(i32::from(
                liteamp_engine::domains::helper(&verb, &host).is_err(),
            ))
        }
        #[cfg(unix)]
        Some("--liteamp-sendmail") => {
            let Some(port) = args
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|p| *p >= 1024)
            else {
                std::process::exit(2)
            };
            std::process::exit(i32::from(liteamp_engine::sendmail::send(port).is_err()))
        }
        _ => {}
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let _ = tray::dashboard(app, "overview");
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .setup(|app| {
            let home = app.path().app_local_data_dir()?;
            let mut workspace = match Workspace::open(home) {
                Ok(w) => w,
                Err(e) => {
                    app.dialog()
                        .message(e)
                        .title("Unable to open LiteAMP")
                        .show({
                            let handle = app.handle().clone();
                            move |_| handle.exit(1)
                        });
                    return Ok(());
                }
            };
            workspace.tray = tray::setup(app.handle()).is_ok();
            let engine = Engine::default();
            engine.sync_window_behavior(workspace.launch_preferences(), workspace.tray);
            app.manage(engine);
            app.manage(Releases::default());
            app.manage(CancelInstall::default());
            app.manage(CancelTemplate::default());
            startup::open_workspace(app.handle(), workspace)?;
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(2));
                let state = handle.state::<Engine>();
                let Some(Ok(engine)) = state.ready.get() else {
                    continue;
                };
                let changed = engine
                    .try_lock()
                    .is_ok_and(|mut w| w.running() && w.reconcile());
                if changed {
                    let _ = handle.emit("liteamp", "changed");
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if window.label() == "tray" {
                    let _ = window.hide();
                } else if let Some(state) = window.try_state::<Engine>() {
                    // Hiding the existing webview preserves edits and leaves services
                    // alone. A real Quit still goes through the shutdown path below.
                    if state.closes_to_tray()
                        && window.app_handle().tray_by_id("liteamp").is_some()
                        && window.hide().is_ok()
                    {
                        return;
                    }
                    if state.ready.get().is_none() {
                        request_quit(window.app_handle().clone());
                    } else {
                        let _ = window.emit_to("main", "liteamp", "close");
                    }
                } else {
                    window.app_handle().exit(1);
                }
            }
            WindowEvent::Focused(false) if window.label() == "tray" => {
                let _ = window.hide();
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            control,
            save_project,
            remove_project,
            select_project,
            save_settings,
            save_launch,
            runtime_defaults,
            startup::startup_enabled,
            startup::set_startup,
            app_info,
            open_repository,
            credentials,
            runtime_packages,
            install_package,
            cancel_install,
            template_catalog,
            choose_parent,
            create_template,
            cancel_template,
            open_admin,
            open_site,
            security_info,
            map_domain,
            trust_authority,
            mail_list,
            mail_read,
            mail_delete,
            terminal,
            choose_root,
            choose_binary,
            reveal_log,
            export_logs,
            hide_window,
            show_dashboard,
            open_tray,
            quit
        ])
        .build(tauri::generate_context!())
        .expect("Could not build LiteAMP");
    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if matches!(
            &event,
            RunEvent::Reopen {
                has_visible_windows: false,
                ..
            }
        ) {
            let _ = tray::dashboard(app, "overview");
        }
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
        {
            if app.try_state::<Engine>().is_some() {
                api.prevent_exit();
                request_quit(app.clone());
            }
        }
    });
}
