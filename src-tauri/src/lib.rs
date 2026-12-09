mod account;
mod commands;
pub mod error;
mod events;
mod http;
mod ipc;
mod prefs;
mod state;
mod update;

use error::{AppError, Context};
use ossi_engine::catalog::Catalog;
use state::{resume_arg, AppState};
use tauri::{Manager, PhysicalPosition, PhysicalSize, WindowEvent};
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
        .manage(account::Account::default())
        .manage(update::Updates::default())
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
            update::start(app.handle());
            // 08 §3.4: the stored sign-in is refreshed once, off the UI thread.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let (status, notice) = handle.state::<account::Account>().start();
                commands::account::announce(&handle, status, notice);
            });
            if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
                if let Err(error) = fit_to_work_area(&window) {
                    log::warn!("{}", error.chain());
                }
            }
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

/// 07 §2: 1120 × 720 does not fit above the taskbar at 150 % on a 1080p
/// screen, so the window shrinks to the work area (down to its minimum size)
/// and is centred in it.
fn fit_to_work_area(window: &tauri::WebviewWindow) -> Result<(), AppError> {
    let Some(monitor) = window
        .current_monitor()
        .context("Reading the monitor of the main window")?
    else {
        return Ok(());
    };
    let area = monitor.work_area();
    let size = window
        .outer_size()
        .context("Reading the size of the main window")?;
    if size.width <= area.size.width && size.height <= area.size.height {
        return Ok(());
    }
    // `set_size` sets the inner size; the outer one adds the resize borders.
    let inner = window
        .inner_size()
        .context("Reading the size of the main window")?;
    let border_w = size.width.saturating_sub(inner.width);
    let border_h = size.height.saturating_sub(inner.height);
    window
        .set_size(PhysicalSize::new(
            inner.width.min(area.size.width.saturating_sub(border_w)),
            inner.height.min(area.size.height.saturating_sub(border_h)),
        ))
        .context("Fitting the main window to the work area")?;
    // The minimum size can keep it larger than asked.
    let size = window
        .outer_size()
        .context("Reading the size of the main window")?;
    let centre = |start: i32, room: u32, used: u32| {
        start.saturating_add(i32::try_from(room.saturating_sub(used) / 2).unwrap_or(0))
    };
    let x = centre(area.position.x, area.size.width, size.width);
    let y = centre(area.position.y, area.size.height, size.height);
    window
        .set_position(PhysicalPosition::new(x, y))
        .context("Centring the main window in the work area")?;
    log::info!(
        "Main window fitted to the work area: {}x{} at {x},{y}",
        size.width,
        size.height
    );
    Ok(())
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
