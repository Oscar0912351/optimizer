mod commands;
pub mod error;
mod ipc;

use error::{AppError, Context};
use tauri::Manager;
use tauri_plugin_log::{Target, TargetKind};

const MAIN_WINDOW: &str = "main";

pub fn run() -> Result<(), AppError> {
    let ipc = ipc::builder();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }))
        .plugin(
            tauri_plugin_log::Builder::new()
                .clear_targets()
                .target(Target::new(TargetKind::Stdout))
                .level(log::LevelFilter::Info)
                .build(),
        )
        .invoke_handler(ipc.invoke_handler())
        .setup(|_app| {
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
