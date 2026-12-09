use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::account::{Account, AccountNotice, AccountStatus, Provider, SignInStep};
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
/// for someone without an account (plan 11 §1); `provider` goes straight
/// to Google, Discord or GitHub (B55).
#[tauri::command]
#[specta::specta]
pub async fn sign_in(
    app: AppHandle,
    create: bool,
    provider: Option<Provider>,
) -> Result<AccountStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let account = app.state::<Account>();
        let (status, notice) = account.sign_in(create, provider, |waiting| {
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

/// One step of a password sign-in on a blocking thread (B55). A finished
/// sign-in is also announced, like the browser sign-in.
async fn step(
    app: AppHandle,
    run: impl FnOnce(&Account) -> SignInStep + Send + 'static,
) -> Result<SignInStep, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let step = run(&app.state::<Account>());
        if let SignInStep::Done { status } = &step {
            announce(&app, status.clone(), None);
        }
        step
    })
    .await
    .map_err(|error| CommandError::Internal {
        message: error.to_string(),
    })
}

/// Email and password typed in the app; they go to Central only (B55).
#[tauri::command]
#[specta::specta]
pub async fn password_sign_in(
    app: AppHandle,
    email: String,
    password: String,
) -> Result<SignInStep, CommandError> {
    step(app, move |account| {
        account.password_sign_in(&email, &password)
    })
    .await
}

/// A new account in Central; it signs in once the emailed code is entered.
#[tauri::command]
#[specta::specta]
pub async fn create_account(
    app: AppHandle,
    username: String,
    email: String,
    password: String,
    accept_terms: bool,
) -> Result<SignInStep, CommandError> {
    step(app, move |account| {
        account.create_account(&username, &email, &password, accept_terms)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn verify_email(app: AppHandle, code: String) -> Result<SignInStep, CommandError> {
    step(app, move |account| account.verify_email(&code)).await
}

#[tauri::command]
#[specta::specta]
pub async fn resend_code(app: AppHandle) -> Result<(), CommandError> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Account>().resend_code())
        .await
        .map_err(|error| CommandError::Internal {
            message: error.to_string(),
        })?
        .map_err(|message| CommandError::Internal { message })
}

#[tauri::command]
#[specta::specta]
pub async fn accept_terms(app: AppHandle) -> Result<SignInStep, CommandError> {
    step(app, |account| account.accept_terms()).await
}

/// `backup`: one of the account's backup codes instead of the app's code.
#[tauri::command]
#[specta::specta]
pub async fn two_factor(
    app: AppHandle,
    code: String,
    backup: bool,
) -> Result<SignInStep, CommandError> {
    step(app, move |account| account.two_factor(&code, backup)).await
}

/// Forgets a password sign-in that waits for a code, the terms or 2FA.
#[tauri::command]
#[specta::specta]
pub fn cancel_password_sign_in(account: State<'_, Account>) {
    account.cancel_password_sign_in();
}
