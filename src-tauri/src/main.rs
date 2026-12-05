#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = ossi_optimizer_lib::run() {
        log::error!("{error}");
        eprintln!("OSSI Optimizer could not start: {error}");
        std::process::exit(1);
    }
}
