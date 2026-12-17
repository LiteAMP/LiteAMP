use super::*;
use liteamp_engine::{DatabaseSnapshot, QueryResult, SiteProgress, SiteSnapshot};
use std::path::PathBuf;
use tauri::ipc::Channel;

// A tray action can change the selection during a native file dialog.
// Validate under the same workspace lock used to perform the operation.
async fn selected<T: Send + 'static>(
    app: AppHandle,
    project_id: String,
    task: impl FnOnce(&mut Workspace) -> Result<T> + Send + 'static,
) -> Result<T> {
    worker(move || {
        with_workspace(&app, |w| {
            w.require_current_project(&project_id)?;
            task(w)
        })
    })
    .await
}

async fn site_change(
    app: AppHandle,
    project_id: String,
    task: impl FnOnce(&mut Workspace) -> Result<()> + Send + 'static,
) -> Result<Snapshot> {
    let handle = app.clone();
    change(app, move |w| {
        w.require_current_project(&project_id)?;
        if handle.state::<composer::Jobs>().busy() {
            return Err("Wait for Composer to finish before making site changes.".into());
        }
        task(w)
    })
    .await
}

#[tauri::command]
pub(super) async fn db_tables(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
) -> Result<Vec<String>> {
    selected(app, project_id, move |w| w.db_tables(id)).await
}
#[tauri::command]
pub(super) async fn db_preview(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
    table: String,
    offset: u32,
) -> Result<QueryResult> {
    selected(app, project_id, move |w| w.db_preview(id, &table, offset)).await
}
#[tauri::command]
pub(super) async fn db_query(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
    sql: String,
) -> Result<QueryResult> {
    selected(app, project_id, move |w| w.db_query(id, &sql)).await
}

async fn sql_file(window: WebviewWindow, save: bool) -> Result<Option<PathBuf>> {
    worker(move || {
        let picker = window
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter("SQL dump", &["sql"]);
        let file = if save {
            picker
                .set_title("Export to a new SQL file")
                .set_file_name("liteamp.sql")
                .blocking_save_file()
        } else {
            picker
                .set_title("Import a trusted SQL dump")
                .blocking_pick_file()
        };
        file.map(|f| f.into_path().map_err(|e| e.to_string()))
            .transpose()
    })
    .await
}

#[tauri::command]
pub(super) async fn db_export(
    app: AppHandle,
    window: WebviewWindow,
    project_id: String,
    id: ServiceId,
) -> Result<bool> {
    let Some(file) = sql_file(window, true).await? else {
        return Ok(false);
    };
    selected(app, project_id, move |w| w.db_export(id, &file)).await?;
    Ok(true)
}
#[tauri::command]
pub(super) async fn db_import(
    app: AppHandle,
    window: WebviewWindow,
    project_id: String,
    id: ServiceId,
) -> Result<bool> {
    let Some(file) = sql_file(window, false).await? else {
        return Ok(false);
    };
    selected(app, project_id, move |w| w.db_import(id, &file)).await?;
    Ok(true)
}

#[tauri::command]
pub(super) async fn db_snapshots(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
) -> Result<Vec<DatabaseSnapshot>> {
    selected(app, project_id, move |w| w.db_snapshots(id)).await
}
#[tauri::command]
pub(super) async fn db_snapshot(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
    name: String,
) -> Result<()> {
    selected(app, project_id, move |w| w.db_snapshot(id, &name)).await
}
#[tauri::command]
pub(super) async fn db_restore(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
    key: String,
) -> Result<()> {
    selected(app, project_id, move |w| w.db_restore(id, &key)).await
}
#[tauri::command]
pub(super) async fn db_delete_snapshot(
    app: AppHandle,
    project_id: String,
    id: ServiceId,
    key: String,
) -> Result<()> {
    selected(app, project_id, move |w| w.db_delete_snapshot(id, &key)).await
}

#[tauri::command]
pub(super) async fn site_snapshots(
    app: AppHandle,
    project_id: String,
) -> Result<Vec<SiteSnapshot>> {
    selected(app, project_id, move |w| w.site_snapshots()).await
}
#[tauri::command]
pub(super) async fn site_snapshot(
    app: AppHandle,
    project_id: String,
    name: String,
    progress: Channel<SiteProgress>,
) -> Result<Snapshot> {
    site_change(app, project_id, move |w| {
        w.site_snapshot_with_progress(&name, &|update| {
            let _ = progress.send(update);
        })
    })
    .await
}
#[tauri::command]
pub(super) async fn site_restore(
    app: AppHandle,
    project_id: String,
    key: String,
    progress: Channel<SiteProgress>,
) -> Result<Snapshot> {
    site_change(app, project_id, move |w| {
        w.site_restore_with_progress(&key, &|update| {
            let _ = progress.send(update);
        })
    })
    .await
}
#[tauri::command]
pub(super) async fn site_delete_snapshot(
    app: AppHandle,
    project_id: String,
    key: String,
    progress: Channel<SiteProgress>,
) -> Result<Snapshot> {
    site_change(app, project_id, move |w| {
        let _ = progress.send(SiteProgress {
            phase: "delete",
            ..Default::default()
        });
        w.site_delete_snapshot(&key)
    })
    .await
}
#[tauri::command]
pub(super) async fn clone_site(
    app: AppHandle,
    project_id: String,
    name: String,
    parent: String,
    folder: String,
    host: String,
    progress: Channel<SiteProgress>,
) -> Result<Snapshot> {
    site_change(app, project_id, move |w| {
        w.clone_site_with_progress(&name, &parent, &folder, &host, &|update| {
            let _ = progress.send(update);
        })
    })
    .await
}
