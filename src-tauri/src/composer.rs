use super::{with_workspace, worker, Engine, Result};
use liteamp_engine::composer::ComposerStatus;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use tauri::{AppHandle, Emitter, Manager};

// Serialize PHAR replacement and commands, independently of the server lock.
// A stop request belongs only to the operation that was active at that time.
#[derive(Default)]
pub(super) struct Jobs {
    active: Mutex<Option<Arc<AtomicBool>>>,
    done: Condvar,
}

impl Jobs {
    pub(super) fn busy(&self) -> bool {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    fn begin(&self, quitting: &AtomicBool) -> Result<Arc<AtomicBool>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if quitting.load(Ordering::Acquire) {
            return Err("LiteAMP is shutting down.".into());
        }
        if active.is_some() {
            return Err("Wait for the current Composer operation or stop it first.".into());
        }
        let cancellation = Arc::new(AtomicBool::new(false));
        *active = Some(cancellation.clone());
        Ok(cancellation)
    }

    fn finish(&self) {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.done.notify_all();
    }

    pub(super) fn stop(&self, wait: bool) {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(token) = active.as_ref() {
            token.store(true, Ordering::Release);
        }
        if wait {
            drop(
                self.done
                    .wait_while(active, |job| job.is_some())
                    .unwrap_or_else(|e| e.into_inner()),
            );
        }
    }
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Event<'a> {
    Output { text: &'a str },
    Download { received: u64, total: u64 },
}

async fn operation<T: Send + 'static>(
    app: AppHandle,
    task: impl FnOnce(&AppHandle, &AtomicBool) -> Result<T> + Send + 'static,
) -> Result<T> {
    let jobs = app.state::<Jobs>();
    let token = jobs.begin(&app.state::<Engine>().quitting)?;
    let handle = app.clone();
    let result = worker(move || task(&handle, &token)).await;
    jobs.finish();
    result
}

#[tauri::command]
pub(super) async fn composer_status(
    app: AppHandle,
    project_id: String,
    check: bool,
) -> Result<ComposerStatus> {
    worker(move || {
        let cli = with_workspace(&app, |w| w.project_cli(&project_id))?;
        Ok(cli.status(check))
    })
    .await
}

#[tauri::command]
pub(super) async fn install_composer(app: AppHandle) -> Result<String> {
    operation(app, |app, token| {
        let installer = with_workspace(app, |w| Ok(w.composer_installer()))?;
        installer.install(&mut |received, total| {
            let _ = app.emit_to(
                "main",
                "composer-progress",
                Event::Download { received, total },
            );
            !token.load(Ordering::Acquire)
        })
    })
    .await
}

#[tauri::command]
pub(super) async fn run_composer(
    app: AppHandle,
    project_id: String,
    command: String,
) -> Result<i32> {
    operation(app, move |app, token| {
        let cli = with_workspace(app, |w| w.project_cli(&project_id))?;
        cli.run(&command, token, &mut |text| {
            let _ = app.emit_to("main", "composer-progress", Event::Output { text });
        })
    })
    .await
}

#[tauri::command]
pub(super) fn cancel_composer(app: AppHandle) {
    app.state::<Jobs>().stop(false);
}

#[tauri::command]
pub(super) async fn composer_terminal(app: AppHandle, project_id: String) -> Result<()> {
    worker(move || with_workspace(&app, |w| w.project_cli(&project_id))?.composer_terminal()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_is_scoped_to_one_operation_and_shutdown_prevents_new_jobs() {
        let jobs = Jobs::default();
        let quitting = AtomicBool::new(false);
        let first = jobs.begin(&quitting).unwrap();
        assert!(jobs.begin(&quitting).is_err());
        jobs.stop(false);
        assert!(first.load(Ordering::Acquire));
        jobs.finish();
        let second = jobs.begin(&quitting).unwrap();
        assert!(!second.load(Ordering::Acquire));
        quitting.store(true, Ordering::Release);
        std::thread::scope(|s| {
            s.spawn(|| jobs.stop(true));
            while !second.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            jobs.finish();
        });
        assert!(jobs.begin(&quitting).is_err());
    }
}
