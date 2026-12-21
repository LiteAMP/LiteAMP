#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod composer;
mod data_tools;
#[cfg(feature = "native-test")]
mod native_test;
mod startup;
mod tray;
mod updates;

use liteamp_engine::{
    mail::{MailMessage, MailSummary},
    suggested_root, write_atomic, Action, Catalog, CreateTemplate, Credentials, LaunchPreferences,
    Manager as Workspace, PhpExtensions, PhpRuntime, Project, RuntimePackage, SecurityInfo,
    ServiceId, Settings, Snapshot, TemplateCatalog, TemplateId, XdebugOptions,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex, OnceLock,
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
    service_started: Condvar,
    quitting: AtomicBool,
    // The main event loop must handle Close even while startup or a service
    // operation owns the workspace. Only publish successfully saved changes.
    close_to_tray: AtomicBool,
    settings_edited: AtomicBool,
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
#[derive(Default)]
struct ChosenModules(Mutex<std::collections::HashSet<String>>);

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
    let monitoring = engine.monitor_needed();
    let result = f(&mut engine);
    // A partially successful start can leave a live service even on error.
    if !monitoring && engine.monitor_needed() {
        state.service_started.notify_one();
    }
    result
}

fn monitor_services(handle: AppHandle) {
    let state = handle.state::<Engine>();
    let Ok(engine) = state.ready.wait() else {
        return;
    };
    // The predicate and the transition to running share the same mutex.
    // Sleep indefinitely with no services, including when launched in the tray.
    while let Ok(workspace) = engine.lock() {
        let Ok(mut active) = state
            .service_started
            .wait_while(workspace, |w| !w.monitor_needed())
        else {
            return;
        };
        let changed = active.poll_services();
        drop(active);
        if changed {
            let _ = handle.emit("liteamp", "changed");
        }
        std::thread::sleep(Duration::from_secs(2));
    }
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
async fn php_extensions(app: AppHandle, runtime: PhpRuntime) -> Result<PhpExtensions> {
    worker(move || with_workspace(&app, |w| w.php_extensions(&runtime))).await
}

async fn change_modules(
    app: AppHandle,
    task: impl FnOnce(&mut Workspace) -> Result<PhpExtensions> + Send + 'static,
) -> Result<PhpExtensions> {
    let handle = app.clone();
    let _ = app.emit("liteamp", "busy");
    let result = worker(move || with_workspace(&handle, task)).await;
    let _ = app.emit("liteamp", "changed");
    result
}

#[tauri::command]
async fn install_xdebug(app: AppHandle, runtime: PhpRuntime) -> Result<PhpExtensions> {
    change_modules(app, move |w| w.install_xdebug(&runtime)).await
}

#[tauri::command]
async fn save_php_extensions(
    app: AppHandle,
    runtime: PhpRuntime,
    enabled: Vec<String>,
    xdebug: XdebugOptions,
) -> Result<PhpExtensions> {
    let handle = app.clone();
    change_modules(app, move |w| {
        if let Some(path) = xdebug.path.as_deref() {
            if w.saved_xdebug_path(&runtime) != Some(path)
                && !handle
                    .state::<ChosenModules>()
                    .0
                    .lock()
                    .is_ok_and(|paths| paths.contains(path))
            {
                return Err("Select a trusted Xdebug module using Browse.".into());
            }
        }
        w.save_php_extensions(&runtime, enabled, xdebug)
    })
    .await
}

#[tauri::command]
async fn choose_xdebug(window: WebviewWindow) -> Result<Option<String>> {
    worker(move || {
        let suffix = if cfg!(windows) { "dll" } else { "so" };
        let Some(p) = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Select a trusted Xdebug module")
            .add_filter("Xdebug", &[suffix])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = p.into_path().map_err(|e| e.to_string())?;
        if !path.is_absolute()
            || !path.is_file()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(suffix))
        {
            return Err(format!("Choose an Xdebug .{suffix} file."));
        }
        let path = path.to_string_lossy().into_owned();
        window
            .state::<ChosenModules>()
            .0
            .lock()
            .map_err(|_| "Cannot remember this selection.")?
            .insert(path.clone());
        Ok(Some(path))
    })
    .await
}

#[tauri::command]
async fn test_xdebug(port: u16) -> Result<bool> {
    if port < 1024 {
        return Err("Choose an IDE port from 1024 to 65535.".into());
    }
    worker(move || {
        let address = (std::net::Ipv4Addr::LOCALHOST, port).into();
        Ok(std::net::TcpStream::connect_timeout(&address, Duration::from_millis(650)).is_ok())
    })
    .await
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
    project_id: Option<String>,
) -> Result<Snapshot> {
    change(app, move |w| match project_id {
        Some(id) => w.control_project(&id, action, service, port),
        None => w.control(action, service, port),
    })
    .await
}
#[tauri::command]
async fn stop_all(app: AppHandle) -> Result<Snapshot> {
    change(app, |w| w.stop_all()).await
}
#[tauri::command]
async fn project_options(
    app: AppHandle,
    id: String,
    root: String,
) -> Result<(Option<Project>, bool)> {
    worker(move || with_workspace(&app, |w| w.project_options(&id, &root))).await
}
#[tauri::command]
async fn save_project(app: AppHandle, project: Project, stop: Option<bool>) -> Result<Snapshot> {
    change(app, move |w| {
        w.save_project_with_stop(project, stop.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn save_project_ports(app: AppHandle, project: Project) -> Result<Snapshot> {
    change(app, move |w| w.save_project_ports(project)).await
}

#[tauri::command]
async fn sync_cms_port(app: AppHandle, project_id: String) -> Result<Snapshot> {
    change(app, move |w| w.sync_cms_port(&project_id)).await
}

#[tauri::command]
async fn discover_projects(app: AppHandle) -> Result<liteamp_engine::Discovery> {
    worker(move || with_workspace(&app, |w| Ok(w.discovery_scan()))?.scan()).await
}

// Persist only an explicit native folder choice. The webview never supplies a
// scan path. Cancelling a change leaves the previous folder and review intact.
#[tauri::command]
async fn choose_discovery_root(
    window: WebviewWindow,
    app: AppHandle,
) -> Result<Option<liteamp_engine::Discovery>> {
    worker(move || {
        let Some(folder) = window
            .dialog()
            .file()
            .set_title("Choose a folder containing your local sites")
            .set_parent(&window)
            .blocking_pick_folder()
        else {
            return Ok(None);
        };
        let root = folder
            .into_path()
            .map_err(|e| e.to_string())?
            .into_os_string()
            .into_string()
            .map_err(|_| "Choose a folder with a UTF-8 path.")?;
        let scan = with_workspace(&app, |w| w.set_discovery_root(root))?;
        let _ = app.emit("liteamp", "changed");
        Ok(Some(scan))
    })
    .await
}

#[tauri::command]
async fn disable_discovery(app: AppHandle) -> Result<Snapshot> {
    change(app, |w| w.set_discovery_root(String::new()).map(|_| ())).await
}

#[tauri::command]
async fn import_projects(app: AppHandle, projects: Vec<Project>) -> Result<Snapshot> {
    change(app, move |w| w.import_projects(projects)).await
}
#[tauri::command]
async fn remove_project(app: AppHandle, id: String, stop: Option<bool>) -> Result<Snapshot> {
    change(app, move |w| w.remove_with_stop(id, stop.unwrap_or(false))).await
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
async fn install_package(
    app: AppHandle,
    id: ServiceId,
    version: Option<String>,
) -> Result<Snapshot> {
    let list = catalog(&app)?;
    app.state::<CancelInstall>()
        .0
        .store(false, Ordering::Release);
    change(app.clone(), move |w| {
        w.install_version_with_progress(&list, id, version.as_deref(), &|p| {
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
async fn template_catalog(app: AppHandle) -> Result<TemplateCatalog> {
    worker(move || {
        let home = app.path().home_dir().map_err(|e| e.to_string())?;
        let data = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
        Ok(liteamp_engine::template_catalog(&home, &data))
    })
    .await
}
#[tauri::command]
async fn refresh_template_catalog(
    app: AppHandle,
    template: TemplateId,
    force: bool,
) -> Result<TemplateCatalog> {
    // A slow publisher must never hold up service controls or the native event loop.
    worker(move || {
        let home = app.path().home_dir().map_err(|e| e.to_string())?;
        let data = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
        liteamp_engine::refresh_template_catalog(&home, &data, template, force)
    })
    .await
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
async fn create_template(app: AppHandle, request: CreateTemplate) -> Result<Snapshot> {
    app.state::<CancelTemplate>()
        .0
        .store(false, Ordering::Release);
    change(app.clone(), move |w| {
        w.create_template(request, &|ev| {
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
async fn open_site(app: AppHandle, project_id: Option<String>, host: Option<String>) -> Result<()> {
    worker(move || {
        let url = with_workspace(&app, |w| match project_id {
            Some(id) => w.project_host_url(&id, host.as_deref()),
            None => w.url(),
        })?;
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
    worker(move || tray::dashboard(&app, &page)).await
}
#[tauri::command]
async fn open_tray(app: AppHandle) -> Result<()> {
    worker(move || tray::show(&app)).await
}

#[tauri::command]
fn set_settings_edited(window: WebviewWindow, edited: bool) {
    if window.label() == "main" {
        window
            .state::<Engine>()
            .settings_edited
            .store(edited, Ordering::Release);
    }
}

#[tauri::command]
async fn quit(app: AppHandle) -> Result<()> {
    let state = app.state::<Engine>();
    if state.quitting.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    app.state::<updates::Session>().cancel();
    let handle = app.clone();
    let stopped = worker(move || {
        handle.state::<composer::Jobs>().stop(true);
        let state = handle.state::<Engine>();
        if let Ok(engine) = state.ready.wait() {
            engine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .stop_all()?;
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
    // Native Quit can arrive while the dashboard is hidden. Reuse the
    // dashboard's review/discard dialog. Confirmed quits call quit directly.
    if app
        .state::<Engine>()
        .settings_edited
        .load(Ordering::Acquire)
    {
        tray::request_dashboard(&app, "close");
        return;
    }
    tauri::async_runtime::spawn(async move {
        if let Err(e) = quit(app.clone()).await {
            tray::request_dashboard(&app, "logs");
            app.dialog()
                .message(e)
                .title("Unable to stop services")
                .show(|_| {});
        }
    });
}

fn main() {
    #[cfg(feature = "native-test")]
    native_test::start();
    // A helper invocation never starts Tauri, loads a project, or runs any
    // application-configured binary with administrator permissions.
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        // Refuse to run a test against a normal desktop build or its workspace.
        #[cfg(not(feature = "native-test"))]
        Some("--liteamp-native-test") => std::process::exit(2),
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
    let context = tauri::generate_context!();
    let builder = tauri::Builder::default();
    #[cfg(feature = "native-test")]
    let (builder, context) = native_test::configure(builder, context);
    let app = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Session::default())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            tray::request_dashboard(app, "overview");
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .setup(|app| {
            #[cfg(not(feature = "native-test"))]
            let home = app.path().app_local_data_dir()?;
            #[cfg(feature = "native-test")]
            let home = native_test::start_workspace();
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
            #[cfg(feature = "native-test")]
            native_test::workspace_opened();
            workspace.tray = tray::setup(app.handle()).is_ok();
            let engine = Engine::default();
            engine.sync_window_behavior(workspace.launch_preferences(), workspace.tray);
            app.manage(engine);
            app.manage(Releases::default());
            app.manage(CancelInstall::default());
            app.manage(CancelTemplate::default());
            app.manage(ChosenModules::default());
            app.manage(composer::Jobs::default());
            startup::open_workspace(app.handle(), workspace);
            let handle = app.handle().clone();
            std::thread::spawn(move || monitor_services(handle));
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
            #[cfg(feature = "native-test")]
            native_test::native_stage,
            snapshot,
            updates::check_app_update,
            updates::install_app_update,
            updates::cancel_app_update,
            composer::composer_status,
            composer::install_composer,
            composer::run_composer,
            composer::cancel_composer,
            composer::composer_terminal,
            data_tools::db_tables,
            data_tools::db_preview,
            data_tools::db_query,
            data_tools::db_export,
            data_tools::db_import,
            data_tools::db_snapshots,
            data_tools::db_snapshot,
            data_tools::db_restore,
            data_tools::db_delete_snapshot,
            data_tools::site_snapshots,
            data_tools::site_snapshot,
            data_tools::site_restore,
            data_tools::site_delete_snapshot,
            data_tools::clone_site,
            php_extensions,
            install_xdebug,
            save_php_extensions,
            choose_xdebug,
            test_xdebug,
            control,
            stop_all,
            project_options,
            save_project,
            save_project_ports,
            sync_cms_port,
            choose_discovery_root,
            discover_projects,
            disable_discovery,
            import_projects,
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
            refresh_template_catalog,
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
            set_settings_edited,
            quit
        ])
        .build(context)
        .expect("Could not build LiteAMP");
    #[cfg(feature = "native-test")]
    native_test::app_built();
    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if matches!(
            &event,
            RunEvent::Reopen {
                has_visible_windows: false,
                ..
            }
        ) {
            tray::request_dashboard(app, "overview");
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
