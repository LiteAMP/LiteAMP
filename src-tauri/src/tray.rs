use std::sync::Mutex;
use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_positioner::{on_tray_event, Position, WindowExt};

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    // On Linux, some desktop environments only support the native menu.
    let menu = MenuBuilder::new(app)
        .text("dashboard", "Dashboard")
        .text("quick", "Quick controls")
        .separator()
        .text("stop-quit", "Stop && Quit")
        .build()?;
    let icon = app
        .default_window_icon()
        .ok_or_else(|| tauri::Error::AssetNotFound("LiteAMP icon".into()))?;
    TrayIconBuilder::with_id("liteamp")
        .icon(icon.clone())
        .tooltip("LiteAMP")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "dashboard" => request_dashboard(app, "overview"),
            "quick" => open_from_tray(app, false),
            "stop-quit" => crate::request_quit(app.clone()),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            on_tray_event(app, &event);
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_from_tray(app, true);
            }
        })
        .build(app)?;
    Ok(())
}

fn open_from_tray(app: &AppHandle, toggle: bool) {
    // WebView2 creation must not block the event loop on Windows.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = quick_controls(&app, toggle) {
            eprintln!("Could not open quick controls. {e}");
            let _ = dashboard(&app, "overview");
        }
    });
}

pub fn show(app: &AppHandle) -> Result<(), String> {
    quick_controls(app, false).map_err(|e| e.to_string())
}

fn quick_controls(app: &AppHandle, toggle: bool) -> tauri::Result<()> {
    // A tray click and the dashboard shortcut may arrive together on first use.
    static OPEN: Mutex<()> = Mutex::new(());
    let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let window = match app.get_webview_window("tray") {
        Some(window) if toggle && window.is_visible()? => return window.hide(),
        Some(window) => window,
        None => WebviewWindowBuilder::new(app, "tray", WebviewUrl::App("index.html#tray".into()))
            .title("LiteAMP · Quick controls")
            .inner_size(380.0, 560.0)
            .decorations(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .focused(false)
            .build()?,
    };
    // Some Wayland compositors reserve placement for the window manager.
    // Keep the controls available even when the platform rejects our position.
    if let Err(e) = position(&window) {
        eprintln!("Using system placement for quick controls. {e}");
    }
    window.show()?;
    window.set_focus()
}

fn position(window: &WebviewWindow) -> tauri::Result<()> {
    window
        .move_window_constrained(Position::TrayCenter)
        .or_else(|_| window.move_window(Position::BottomRight))?;
    // The positioner constrains to screen edges. Also clear taskbars and docks.
    if let Some(monitor) = window.current_monitor()? {
        let area = monitor.work_area();
        let size = window.outer_size()?;
        let pos = window.outer_position()?;
        let right = area.position.x + area.size.width.saturating_sub(size.width) as i32;
        let bottom = area.position.y + area.size.height.saturating_sub(size.height) as i32;
        let x = pos.x.clamp(area.position.x, right);
        let y = pos.y.clamp(area.position.y, bottom);
        if (x, y) != (pos.x, pos.y) {
            window.set_position(tauri::PhysicalPosition::new(x, y))?;
        }
    }
    Ok(())
}

// Never construct a WebView synchronously in a tray, single-instance or
// reopen callback. WebView2 needs the native event loop to be running.
pub fn request_dashboard(app: &AppHandle, page: &'static str) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = dashboard(&app, page) {
            let handle = app.clone();
            app.dialog()
                .message(error)
                .title("Could not open LiteAMP")
                .show(move |_| {
                    if handle.tray_by_id("liteamp").is_none() {
                        crate::request_quit(handle);
                    }
                });
        }
    });
}

pub fn dashboard(app: &AppHandle, page: &str) -> Result<(), String> {
    if !matches!(
        page,
        "overview"
            | "about"
            | "close"
            | "settings"
            | "logs"
            | "mail"
            | "general"
            | "runtimes"
            | "web"
            | "apache"
            | "php"
            | "mysql"
            | "postgresql"
    ) {
        return Err("Unknown dashboard page.".into());
    }
    // A tray click, a second launch and a service error can all request
    // the same first window. Only workers take this lock.
    static OPEN: Mutex<()> = Mutex::new(());
    let _guard = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if app
        .try_state::<crate::Engine>()
        .is_none_or(|s| s.quitting.load(std::sync::atomic::Ordering::Acquire))
    {
        return Ok(());
    }
    let (main, created) = match app.get_webview_window("main") {
        Some(window) => (window, false),
        None => {
            let mut config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .ok_or("Missing dashboard configuration.")?
                .clone();
            // An event sent before the first Svelte subscription would be lost.
            if page != "overview" {
                config.url = WebviewUrl::App(format!("index.html#{page}").into());
            }
            #[cfg(feature = "native-test")]
            crate::native_test::window_start();
            let window = WebviewWindowBuilder::from_config(app, &config)
                .and_then(|builder| builder.build())
                .map_err(|e| e.to_string())?;
            #[cfg(feature = "native-test")]
            crate::native_test::window_created();
            (window, true)
        }
    };
    if let Some(tray) = app.get_webview_window("tray") {
        let _ = tray.hide();
    }
    // Window managers may decline focus or unminimize on a hidden window.
    // Neither should prevent opening the dashboard from the tray.
    if !created {
        let _ = main.unminimize();
    }
    main.show().map_err(|e| e.to_string())?;
    let _ = main.set_focus();
    if created {
        return Ok(());
    }
    // Reopening the hidden dashboard should not navigate away from an editor.
    // Explicit tray destinations such as Logs still select the requested page.
    if page == "overview"
        && app
            .try_state::<crate::Engine>()
            .is_some_and(|s| s.closes_to_tray())
    {
        return Ok(());
    }
    app.emit_to("main", "liteamp", page)
        .map_err(|e| e.to_string())
}
