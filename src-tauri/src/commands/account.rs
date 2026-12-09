use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::account::{Account, AccountNotice, AccountStatus};
use crate::error::CommandError;
use crate::events::AccountChangedEvent;

/// Tells the UI, also when the change did not come from a command (08 §3.7).
pub fn announce(
    app: &AppHandle,
    status: AccountStatus,
    notice: Option<AccountNotice>,
) -> AccountStatus {
    if let Err(error) = (AccountChangedEvent {
        status: status.clone(),
        notice,
    })
    .emit(app)
    {
        log::warn!("account: the change could not be sent: {error}");
    }
    status
}

#[tauri::command]
#[specta::specta]
pub fn account_status(account: State<'_, Account>) -> AccountStatus {
    account.status()
}

/// Opens OSSI's sign-in in the user's browser and waits for it (08 §3.2):
/// done, cancelled, failed or 5 minutes. `create` opens the sign-up form
/// for someone without an account (plan 11 §1).
#[tauri::command]
#[specta::specta]
pub async fn sign_in(app: AppHandle, create: bool) -> Result<AccountStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let account = app.state::<Account>();
        let (status, notice) = account.sign_in(create, |waiting| {
            announce(&app, waiting, None);
        });
        announce(&app, status, notice)
    })
    .await
    .map_err(|error| CommandError::Internal {
        message: error.to_string(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn cancel_sign_in(account: State<'_, Account>) {
    account.cancel_sign_in();
}

#[tauri::command]
#[specta::specta]
pub async fn sign_out(app: AppHandle) -> Result<AccountStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (status, notice) = app.state::<Account>().sign_out();
        announce(&app, status, notice)
    })
    .await
    .map_err(|error| CommandError::Internal {
        message: error.to_string(),
    })
}

/// Only while signing in; the link has only public values (08 §3.2).
#[tauri::command]
#[specta::specta]
pub fn copy_sign_in_link(account: State<'_, Account>) -> Result<(), CommandError> {
    account
        .copy_sign_in_link()
        .map_err(|message| CommandError::Internal { message })
}
