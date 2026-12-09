//! OSSI sign-in (08 §3): loopback and PKCE in the user's own browser, or
//! email and password typed in the app (`password.rs`, B55). Tokens only in
//! Rust, the refresh token sealed with DPAPI. Signing in only gives identity
//! (B11); nothing in the app depends on it.

mod avatar;
mod clipboard;
pub(crate) mod crypto;
mod loopback;
mod password;
mod store;

pub use password::SignInStep;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::http;

const CLIENT_ID: &str = "ossi-optimizer";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// What the UI may know about the account (08 §3.5). Never a token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AccountStatus {
    Guest,
    /// Waiting for the browser. `browser_opened` is false when Explorer could
    /// not open it, so the UI offers `Copy sign-in link`. `provider` is the
    /// button the user chose, when it was Google, Discord or GitHub.
    SigningIn {
        browser_opened: bool,
        provider: Option<Provider>,
    },
    /// `offline`: Central could not be reached at start; the stored name is shown.
    /// `avatar` is the account's picture as a `data:` URL (B53); without one
    /// the UI draws Central's initials.
    SignedIn {
        handle: String,
        display_name: Option<String>,
        avatar: Option<String>,
        offline: bool,
    },
    Unavailable {
        reason: UnavailableReason,
    },
}

/// A sign-in provider Central knows (B55). The browser goes straight to it
/// instead of Central's login form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Google,
    Discord,
    Github,
}

impl Provider {
    fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Discord => "discord",
            Self::Github => "github",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    /// UAC was approved by another administrator than the user at the
    /// machine, so the browser and the tokens would belong to two people.
    OtherAccount,
}

/// A calm message to show once, with the status change (07 §5.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AccountNotice {
    SignInFailed,
    SignedOut,
    SignedOutOffline,
}

#[derive(Default)]
struct Inner {
    status: Option<AccountStatus>,
    access_token: Option<String>,
    link: Option<String>,
    cancel: Option<Arc<AtomicBool>>,
    /// A password sign-in waiting for the emailed code, the terms or 2FA.
    pending: Option<password::Pending>,
}

#[derive(Default)]
pub struct Account(Mutex<Inner>);

fn lock(account: &Account) -> MutexGuard<'_, Inner> {
    account.0.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Deserialize)]
struct UserPayload {
    username: Option<String>,
    name: Option<String>,
    #[serde(rename = "avatarUrl")]
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct TokenPayload {
    #[serde(rename = "accessToken")]
    access_token: Option<String>,
    #[serde(rename = "refreshToken")]
    refresh_token: Option<String>,
    user: Option<UserPayload>,
}

#[derive(Deserialize)]
struct MePayload {
    user: Option<UserPayload>,
}

enum Call<T> {
    Ok(T),
    /// Central answered and refused (expired, revoked, blocked).
    Refused,
    /// Central could not be reached.
    Offline,
}

/// One request to Central. None when Central could not be reached. Only the
/// event, the status and the duration are logged (08 §3.5), never a body.
fn send(
    method: &str,
    path: &str,
    bearer: Option<&str>,
    json: Option<serde_json::Value>,
) -> Option<http::Response> {
    let started = Instant::now();
    let body = json.map(|v| v.to_string());
    match http::request(method, path, bearer, body.as_deref()) {
        Ok(response) => {
            log::info!(
                "account: {method} {path} -> {} in {} ms",
                response.status,
                started.elapsed().as_millis()
            );
            Some(response)
        }
        Err(e) => {
            log::info!(
                "account: {method} {path} failed after {} ms: {e}",
                started.elapsed().as_millis()
            );
            None
        }
    }
}

fn call<T: for<'de> Deserialize<'de>>(
    method: &str,
    path: &str,
    bearer: Option<&str>,
    json: Option<serde_json::Value>,
) -> Call<T> {
    let Some(response) = send(method, path, bearer, json) else {
        return Call::Offline;
    };
    if (200..300).contains(&response.status) {
        match serde_json::from_slice(&response.body) {
            Ok(value) => Call::Ok(value),
            Err(e) => {
                log::warn!("account: unexpected answer from {path}: {e}");
                Call::Offline
            }
        }
    } else if response.status == 400 || response.status == 401 || response.status == 403 {
        Call::Refused
    } else {
        Call::Offline
    }
}

fn signed_in(saved: &store::Saved, offline: bool) -> AccountStatus {
    AccountStatus::SignedIn {
        handle: saved.handle.clone(),
        display_name: saved.display_name.clone(),
        avatar: saved.avatar.clone(),
        offline,
    }
}

/// The picture to keep: the one Central points to now, or the stored one
/// when Central did not say or the picture could not be read.
fn picture(user: Option<&UserPayload>, previous: Option<&store::Saved>) -> Option<String> {
    let stored = || previous.and_then(|p| p.avatar.clone());
    let Some(user) = user else {
        return stored();
    };
    let url = user.avatar_url.as_deref().filter(|url| !url.is_empty())?;
    match avatar::fetch(url) {
        Ok(picture) => Some(picture),
        Err(e) => {
            log::info!("account: the picture could not be read ({e})");
            stored()
        }
    }
}

impl Account {
    pub fn status(&self) -> AccountStatus {
        lock(self).status.clone().unwrap_or(AccountStatus::Guest)
    }

    fn set(&self, status: AccountStatus) -> AccountStatus {
        lock(self).status = Some(status.clone());
        status
    }

    /// Once at start, on a background thread (08 §3.4): the stored sign-in is
    /// refreshed and read again. Returns the status and a notice for the UI.
    pub fn start(&self) -> (AccountStatus, Option<AccountNotice>) {
        if engine_interactive() == Some(false) {
            let reason = UnavailableReason::OtherAccount;
            return (self.set(AccountStatus::Unavailable { reason }), None);
        }
        let Some(saved) = store::load() else {
            return (self.set(AccountStatus::Guest), None);
        };
        self.set(signed_in(&saved, true));
        self.refresh(saved)
    }

    fn refresh(&self, saved: store::Saved) -> (AccountStatus, Option<AccountNotice>) {
        let tokens = match call::<TokenPayload>(
            "POST",
            "/api/auth/refresh",
            None,
            Some(serde_json::json!({ "refreshToken": saved.refresh_token })),
        ) {
            Call::Ok(tokens) => tokens,
            Call::Refused => {
                store::delete();
                lock(self).access_token = None;
                return (
                    self.set(AccountStatus::Guest),
                    Some(AccountNotice::SignedOut),
                );
            }
            Call::Offline => return (self.set(signed_in(&saved, true)), None),
        };
        match self.keep(tokens, Some(&saved)) {
            Some(saved) => (self.set(signed_in(&saved, false)), None),
            None => (
                self.set(AccountStatus::Guest),
                Some(AccountNotice::SignedOut),
            ),
        }
    }

    /// Saves a rotated refresh token before the old one is dropped, reads
    /// `/api/auth/me` and keeps the access token in memory. A failed save
    /// signs out locally (08 §3.4).
    fn keep(&self, tokens: TokenPayload, previous: Option<&store::Saved>) -> Option<store::Saved> {
        let (Some(access), Some(refresh)) = (tokens.access_token, tokens.refresh_token) else {
            log::warn!("account: Central answered without tokens");
            store::delete();
            return None;
        };
        let user = match call::<MePayload>("GET", "/api/auth/me", Some(&access), None) {
            Call::Ok(me) => me.user.or(tokens.user),
            _ => tokens.user,
        };
        let handle = user
            .as_ref()
            .and_then(|u| u.username.clone())
            .or_else(|| previous.map(|p| p.handle.clone()))?;
        let avatar = picture(user.as_ref(), previous);
        let saved = store::Saved {
            refresh_token: refresh,
            handle,
            display_name: user
                .and_then(|u| u.name)
                .or_else(|| previous.and_then(|p| p.display_name.clone())),
            avatar,
        };
        if let Err(e) = store::save(&saved) {
            log::warn!("account: the sign-in could not be stored ({e}); signing out on this PC");
            store::delete();
            return None;
        }
        lock(self).access_token = Some(access);
        Some(saved)
    }

    /// The whole sign-in in the browser (08 §3.2). `create` asks Central to
    /// show its sign-up form to someone who is not signed in there (plan 11
    /// §1); `provider` sends the browser straight to Google, Discord or GitHub
    /// (B55). `on_waiting` is told once the browser has been asked to open.
    /// Returns when signed in, cancelled or failed.
    pub fn sign_in(
        &self,
        create: bool,
        provider: Option<Provider>,
        on_waiting: impl FnOnce(AccountStatus),
    ) -> (AccountStatus, Option<AccountNotice>) {
        if matches!(
            self.status(),
            AccountStatus::Unavailable { .. } | AccountStatus::SigningIn { .. }
        ) {
            return (self.status(), None);
        }
        lock(self).pending = None;
        let failed = |account: &Account| {
            (
                account.set(AccountStatus::Guest),
                Some(AccountNotice::SignInFailed),
            )
        };
        let (pkce, listener) = match (crypto::pkce(), loopback::bind()) {
            (Ok(pkce), Ok(listener)) => (pkce, listener),
            (Err(e), _) => {
                log::warn!("account: sign-in could not start: {e}");
                return failed(self);
            }
            (_, Err(e)) => {
                log::warn!("account: the loopback listener could not start: {e}");
                return failed(self);
            }
        };
        let redirect_uri = listener.redirect_uri();
        let link = format!(
            "https://{}/authorize?client_id={CLIENT_ID}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&state={}{}{}",
            http::HOST,
            redirect_uri.replace(':', "%3A").replace('/', "%2F"),
            pkce.challenge,
            pkce.state,
            if create { "&intent=register" } else { "" },
            provider.map(|p| format!("&provider={}", p.as_str())).unwrap_or_default()
        );
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut inner = lock(self);
            inner.link = Some(link.clone());
            inner.cancel = Some(cancel.clone());
        }
        let browser_opened = crate::commands::external::open(&link).is_ok();
        on_waiting(self.set(AccountStatus::SigningIn {
            browser_opened,
            provider,
        }));

        let wait = listener.wait(&pkce.state, &cancel, Instant::now() + SIGN_IN_TIMEOUT);
        drop(listener);
        {
            let mut inner = lock(self);
            inner.link = None;
            inner.cancel = None;
        }
        let code = match wait {
            loopback::Wait::Code(code) => code,
            loopback::Wait::Cancelled => return (self.set(AccountStatus::Guest), None),
            loopback::Wait::TimedOut | loopback::Wait::Refused => {
                log::info!("account: sign-in ended without a code ({wait:?})");
                return failed(self);
            }
        };
        let tokens = match call::<TokenPayload>(
            "POST",
            "/api/auth/oauth/exchange",
            None,
            Some(serde_json::json!({
                "code": code,
                "code_verifier": pkce.verifier,
                "client_id": CLIENT_ID,
                "redirect_uri": redirect_uri,
            })),
        ) {
            Call::Ok(tokens) => tokens,
            Call::Refused | Call::Offline => return failed(self),
        };
        match self.keep(tokens, None) {
            Some(saved) => (self.set(signed_in(&saved, false)), None),
            None => failed(self),
        }
    }

    pub fn cancel_sign_in(&self) {
        if let Some(cancel) = &lock(self).cancel {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn copy_sign_in_link(&self) -> Result<(), String> {
        let link = lock(self).link.clone().ok_or("no sign-in is waiting")?;
        clipboard::copy(&link)
    }

    /// Ends the session in Central too (08 §3.6). The file goes, also when
    /// Central cannot be reached.
    pub fn sign_out(&self) -> (AccountStatus, Option<AccountNotice>) {
        let token = {
            let mut inner = lock(self);
            inner.pending = None;
            inner.access_token.take()
        };
        let reached = match token {
            Some(token) => !matches!(
                call::<serde_json::Value>(
                    "POST",
                    "/api/auth/logout",
                    Some(&token),
                    Some(serde_json::json!({}))
                ),
                Call::Offline
            ),
            None => false,
        };
        store::delete();
        let notice = if reached {
            AccountNotice::SignedOut
        } else {
            AccountNotice::SignedOutOffline
        };
        (self.set(AccountStatus::Guest), Some(notice))
    }
}

/// Some(false) when another administrator approved UAC (08 §3.3).
fn engine_interactive() -> Option<bool> {
    match ossi_engine::profile::process_is_interactive_user() {
        Ok(same) => Some(same),
        Err(reason) => {
            log::info!(
                "account: who sits at the machine is unknown ({reason}); sign-in stays available"
            );
            None
        }
    }
}
