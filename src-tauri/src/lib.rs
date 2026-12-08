mod commands;
pub mod error;
mod events;
mod ipc;
mod state;

use error::{AppError, Context};
use ossi_engine::catalog::Catalog;
use state::{resume_arg, AppState};
use tauri::{Manager, WindowEvent};
use tauri_plugin_log::{Target, TargetKind};
use tauri_specta::Event;

const MAIN_WINDOW: &str = "main";

pub fn run() -> Result<(), AppError> {
    let catalog = Catalog::embedded().map_err(|errors| AppError::Catalog {
        errors: errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "),
    })?;
    let launch_run = resume_arg(std::env::args().skip(1));
    let ipc = ipc::builder();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // 08 §6.1: a second start, for example from the one-time task,
            // passes its run id to the open window.
            if let Some(run) = resume_arg(args.into_iter().skip(1)) {
                app.state::<AppState>().set_launch_run(Some(run.clone()));
                if let Err(error) = (events::ResumeEvent { run }).emit(app) {
                    log::warn!("Second start: the run id could not be sent: {error}");
                }
            }
            focus_main_window(app);
        }))
        .plugin(
            tauri_plugin_log::Builder::new()
                .clear_targets()
                .target(Target::new(TargetKind::Stdout))
                .level(log::LevelFilter::Info)
                .build(),
        )
        .manage(AppState::new(catalog, launch_run))
        .invoke_handler(ipc.invoke_handler())
        .on_window_event(|window, event| {
            // 05 §7.4: closing during an apply asks first.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<AppState>().is_applying() {
                    api.prevent_close();
                    if let Err(error) = events::CloseRequestedEvent.emit(window.app_handle()) {
                        log::warn!("Closing during apply: the UI could not be asked: {error}");
                    }
                }
            }
        })
        .setup(move |app| {
            ipc.mount_events(app);
            log::info!(
                "OSSI Optimizer {} started (engine {})",
                env!("CARGO_PKG_VERSION"),
                ossi_engine::VERSION
            );
            Ok(())
        })
        .run(tauri::generate_context!())
        .context("Running the app")
}

fn focus_main_window(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        log::warn!("Second start: the main window does not exist");
        return;
    };
    let result = window
        .unminimize()
        .and_then(|()| window.show())
        .and_then(|()| window.set_focus());
    if let Err(error) = result.context("Focusing the main window on second start") {
        log::warn!("{}", error.chain());
    }
}
