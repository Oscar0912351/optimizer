//! OSSI Optimizer system engine.
//!
//! Owns all system logic: scanning, the embedded tweak catalogue, planning,
//! applying with snapshot and read-back verification, undo and measurement.
//! The engine knows nothing about Tauri, windows or the network.

/// Engine version. Always equal to the app version (one workspace version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod apply;
pub mod catalog;
pub mod measure;
pub mod ops;
pub mod planner;
pub mod profile;
pub mod reboot;
pub mod run;
pub mod scan;
pub mod startup;
pub mod state;
pub mod store;
mod sys;

pub use sys::wmi::ComScope;
