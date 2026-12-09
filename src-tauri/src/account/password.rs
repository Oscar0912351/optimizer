//! Signing in with email and password typed in the app (B55). The password
//! goes to Central only, over TLS, and stays in memory only while Central
//! waits for the emailed code or the terms; it is never written or logged.
//! Central answers a one-time code bound to this sign-in's PKCE challenge. The
//! app redeems it at the same exchange as the browser sign-in, which asks a
//! 2FA account for its code.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::{crypto, lock, send, signed_in, Account, AccountStatus, TokenPayload, CLIENT_ID};

/// Central keeps an emailed code for 10 minutes and a 2FA challenge for 5;
/// the password is not kept longer than this.
const PENDING_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Where a password sign-in stands after each call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum SignInStep {
    /// Signed in. The status is also sent as an event.
    Done { status: AccountStatus },
    /// A 6-digit code was emailed to `email`; the account must confirm it.
    VerifyEmail { email: String },
    /// A code from the authenticator app, or one of the backup codes.
    TwoFactor,
    /// The current terms and privacy policy must be accepted first.
    AcceptTerms,
    /// `message` is Central's own English text when it says more than the
    /// reason, e.g. what is wrong with a username or how long to wait.
    Failed {
        reason: SignInError,
        message: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SignInError {
    /// Wrong email or password, or an account without a password (it signs
    /// in with Google, Discord or GitHub).
    WrongCredentials,
    TooManyAttempts,
    /// The account or this network is blocked.
    Blocked,
    WrongCode,
    CodeExpired,
    /// The email or username is taken.
    AccountExists,
    /// Central refused what was typed; `message` says why.
    Invalid,
    /// The account must choose a username on ossidev.dk first.
    FinishInBrowser,
    /// Nothing is waiting any more: start again.
    Expired,
    Offline,
    Failed,
}

/// Kept in memory between two calls of one sign-in.
pub(super) enum Pending {
    Credentials {
        email: String,
        password: String,
        since: Instant,
    },
    TwoFactor {
        token: String,
        since: Instant,
    },
}

impl Pending {
    fn since(&self) -> Instant {
        match self {
            Self::Credentials { since, .. } | Self::TwoFactor { since, .. } => *since,
        }
    }
}

#[derive(Deserialize, Default)]
struct Refusal {
    error: Option<String>,
    code: Option<String>,
}

#[derive(Deserialize)]
struct CodePayload {
    code: String,
}

#[derive(Deserialize)]
struct ExchangePayload {
    #[serde(rename = "requires2FA", default)]
    requires_two_factor: bool,
    #[serde(rename = "pending2FAToken")]
    pending_token: Option<String>,
    #[serde(flatten)]
    tokens: TokenPayload,
}

/// What a refused answer means, before anything is kept or dropped.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    VerifyEmail,
    AcceptTerms,
    Failed(SignInError, Option<String>),
}

fn refusal(status: u32, body: &[u8]) -> Answer {
    use SignInError as E;
    let r: Refusal = serde_json::from_slice(body).unwrap_or_default();
    match (status, r.code.as_deref()) {
        (403, Some("email_not_verified")) => Answer::VerifyEmail,
        (403, Some("terms_required")) => Answer::AcceptTerms,
        (400, Some("verification_code_invalid")) => Answer::Failed(E::WrongCode, None),
        (400, Some("verification_code_expired")) => Answer::Failed(E::CodeExpired, None),
        (409, Some("needs_username")) => Answer::Failed(E::FinishInBrowser, None),
        (409, _) => Answer::Failed(E::AccountExists, None),
        (400, _) => Answer::Failed(E::Invalid, r.error),
        (401, _) => Answer::Failed(E::WrongCredentials, None),
        (403, _) => Answer::Failed(E::Blocked, None),
        (429, _) => Answer::Failed(E::TooManyAttempts, r.error),
        _ => Answer::Failed(E::Failed, None),
    }
}

/// Central refuses a 2FA code with 401 both for a wrong code and for a
/// challenge that has run out; only the text tells them apart.
fn two_factor_refusal(status: u32, body: &[u8]) -> SignInError {
    let r: Refusal = serde_json::from_slice(body).unwrap_or_default();
    let error = r.error.unwrap_or_default().to_ascii_lowercase();
    match status {
        429 => SignInError::TooManyAttempts,
        400 | 401 if error.contains("challenge") || error.contains("session") => {
            SignInError::Expired
        }
        400 | 401 => SignInError::WrongCode,
        _ => SignInError::Failed,
    }
}

fn failed(reason: SignInError) -> SignInStep {
    SignInStep::Failed {
        reason,
        message: None,
    }
}

fn ok(status: u32) -> bool {
    (200..300).contains(&status)
}

impl Account {
    fn pending(&self) -> Option<Pending> {
        let pending = lock(self).pending.take()?;
        (pending.since().elapsed() < PENDING_TIMEOUT).then_some(pending)
    }

    fn keep_pending(&self, pending: Pending) {
        lock(self).pending = Some(pending);
    }

    /// Only a guest signs in; the screen offers nothing else.
    fn guest(&self) -> bool {
        matches!(self.status(), AccountStatus::Guest)
    }

    pub fn password_sign_in(&self, email: &str, password: &str) -> SignInStep {
        lock(self).pending = None;
        if !self.guest() {
            return failed(SignInError::Failed);
        }
        self.with_password(
            email.trim().to_owned(),
            password.to_owned(),
            Instant::now(),
            false,
            None,
        )
    }

    /// The code from the verification email, with the kept email and password.
    pub fn verify_email(&self, code: &str) -> SignInStep {
        match self.pending() {
            Some(Pending::Credentials {
                email,
                password,
                since,
            }) => self.with_password(email, password, since, false, Some(code.trim())),
            _ => failed(SignInError::Expired),
        }
    }

    pub fn accept_terms(&self) -> SignInStep {
        match self.pending() {
            Some(Pending::Credentials {
                email,
                password,
                since,
            }) => self.with_password(email, password, since, true, None),
            _ => failed(SignInError::Expired),
        }
    }

    /// A new code to the kept email. Central answers the same whether or not
    /// the account exists, so only "not reached" is an error.
    pub fn resend_code(&self) -> Result<(), String> {
        let Some(Pending::Credentials {
            email, password, ..
        }) = self.pending()
        else {
            return Err("no sign-in is waiting for a code".to_owned());
        };
        let body = serde_json::json!({ "email": email, "app": "optimizer" });
        let sent = send("POST", "/api/auth/resend-code", None, Some(body));
        // The new code is valid for 10 minutes from now.
        self.keep_pending(Pending::Credentials {
            email,
            password,
            since: Instant::now(),
        });
        match sent {
            Some(r) if ok(r.status) => Ok(()),
            Some(r) => Err(format!("Central answered {}", r.status)),
            None => Err("Central could not be reached".to_owned()),
        }
    }

    pub fn two_factor(&self, code: &str, backup: bool) -> SignInStep {
        let Some(Pending::TwoFactor { token, since }) = self.pending() else {
            return failed(SignInError::Expired);
        };
        let field = if backup { "backupCode" } else { "totpCode" };
        let body = serde_json::json!({ "pending2FAToken": token, field: code.trim() });
        let Some(response) = send("POST", "/api/auth/2fa/challenge", None, Some(body)) else {
            self.keep_pending(Pending::TwoFactor { token, since });
            return failed(SignInError::Offline);
        };
        if ok(response.status) {
            return match serde_json::from_slice::<TokenPayload>(&response.body) {
                Ok(tokens) => self.finish(tokens),
                Err(e) => {
                    log::warn!("account: unexpected answer to the 2FA code: {e}");
                    failed(SignInError::Failed)
                }
            };
        }
        let reason = two_factor_refusal(response.status, &response.body);
        log::info!("account: the 2FA code was refused ({reason:?})");
        if matches!(
            reason,
            SignInError::WrongCode | SignInError::TooManyAttempts
        ) {
            self.keep_pending(Pending::TwoFactor { token, since });
        }
        failed(reason)
    }

    /// Creates the account in Central (`auth/register`). Central emails a
    /// code, and the account signs in once it is confirmed (`verify_email`).
    pub fn create_account(
        &self,
        username: &str,
        email: &str,
        password: &str,
        accept_terms: bool,
    ) -> SignInStep {
        lock(self).pending = None;
        if !self.guest() {
            return failed(SignInError::Failed);
        }
        let email = email.trim().to_owned();
        let body = serde_json::json!({
            "username": username.trim(),
            "email": email,
            "password": password,
            "acceptTerms": accept_terms,
            "app": "optimizer",
        });
        let Some(response) = send("POST", "/api/auth/register", None, Some(body)) else {
            return failed(SignInError::Offline);
        };
        if ok(response.status) {
            self.keep_pending(Pending::Credentials {
                email: email.clone(),
                password: password.to_owned(),
                since: Instant::now(),
            });
            return SignInStep::VerifyEmail { email };
        }
        match refusal(response.status, &response.body) {
            Answer::Failed(reason, message) => {
                log::info!("account: the account was not created ({reason:?})");
                SignInStep::Failed { reason, message }
            }
            other => {
                log::warn!("account: unexpected answer to creating an account ({other:?})");
                failed(SignInError::Failed)
            }
        }
    }

    pub fn cancel_password_sign_in(&self) {
        lock(self).pending = None;
    }

    fn with_password(
        &self,
        email: String,
        password: String,
        since: Instant,
        accept_terms: bool,
        code: Option<&str>,
    ) -> SignInStep {
        let pkce = match crypto::pkce() {
            Ok(pkce) => pkce,
            Err(e) => {
                log::warn!("account: sign-in could not start: {e}");
                return failed(SignInError::Failed);
            }
        };
        let mut body = serde_json::json!({
            "client_id": CLIENT_ID,
            "code_challenge": pkce.challenge,
            "code_challenge_method": "S256",
            "email": email,
            "password": password,
        });
        if accept_terms {
            body["acceptTerms"] = serde_json::Value::Bool(true);
        }
        if let Some(code) = code {
            body["verificationCode"] = serde_json::Value::String(code.to_owned());
        }
        // A later step (code or terms) may be tried again after these.
        let retry = |account: &Account, step: SignInStep| {
            if code.is_some() || accept_terms {
                account.keep_pending(Pending::Credentials {
                    email: email.clone(),
                    password: password.clone(),
                    since,
                });
            }
            step
        };
        let Some(response) = send("POST", "/api/auth/authorize/password", None, Some(body)) else {
            return retry(self, failed(SignInError::Offline));
        };
        if ok(response.status) {
            return match serde_json::from_slice::<CodePayload>(&response.body) {
                Ok(answer) => self.redeem(&answer.code, &pkce.verifier),
                Err(e) => {
                    log::warn!("account: unexpected answer to the sign-in: {e}");
                    failed(SignInError::Failed)
                }
            };
        }
        let answer = refusal(response.status, &response.body);
        log::info!("account: the password sign-in stopped ({answer:?})");
        let wait = |account: &Account, step: SignInStep| {
            account.keep_pending(Pending::Credentials {
                email: email.clone(),
                password: password.clone(),
                since,
            });
            step
        };
        match answer {
            Answer::VerifyEmail => wait(
                self,
                SignInStep::VerifyEmail {
                    email: email.clone(),
                },
            ),
            Answer::AcceptTerms => wait(self, SignInStep::AcceptTerms),
            Answer::Failed(
                reason @ (SignInError::WrongCode
                | SignInError::CodeExpired
                | SignInError::TooManyAttempts
                | SignInError::Failed),
                message,
            ) => retry(self, SignInStep::Failed { reason, message }),
            Answer::Failed(reason, message) => SignInStep::Failed { reason, message },
        }
    }

    /// The same exchange as the browser sign-in; a 2FA account answers with a
    /// challenge first.
    fn redeem(&self, code: &str, verifier: &str) -> SignInStep {
        let body = serde_json::json!({
            "code": code,
            "code_verifier": verifier,
            "client_id": CLIENT_ID,
        });
        let Some(response) = send("POST", "/api/auth/oauth/exchange", None, Some(body)) else {
            return failed(SignInError::Offline);
        };
        if !ok(response.status) {
            let answer = refusal(response.status, &response.body);
            log::warn!("account: the exchange refused the code ({answer:?})");
            return failed(SignInError::Failed);
        }
        let payload = match serde_json::from_slice::<ExchangePayload>(&response.body) {
            Ok(payload) => payload,
            Err(e) => {
                log::warn!("account: unexpected answer from the exchange: {e}");
                return failed(SignInError::Failed);
            }
        };
        match (payload.requires_two_factor, payload.pending_token) {
            (true, Some(token)) => {
                self.keep_pending(Pending::TwoFactor {
                    token,
                    since: Instant::now(),
                });
                SignInStep::TwoFactor
            }
            (true, None) => {
                log::warn!("account: Central asked for 2FA without a challenge");
                failed(SignInError::Failed)
            }
            (false, _) => self.finish(payload.tokens),
        }
    }

    fn finish(&self, tokens: TokenPayload) -> SignInStep {
        match self.keep(tokens, None) {
            Some(saved) => SignInStep::Done {
                status: self.set(signed_in(&saved, false)),
            },
            None => failed(SignInError::Failed),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    fn body(json: &str) -> Vec<u8> {
        json.as_bytes().to_vec()
    }

    #[test]
    fn reads_what_central_refused() {
        use SignInError as E;
        let cases: [(u32, &str, Answer); 11] = [
            (
                403,
                r#"{"error":"x","code":"email_not_verified","needsVerification":true}"#,
                Answer::VerifyEmail,
            ),
            (
                403,
                r#"{"error":"x","code":"terms_required"}"#,
                Answer::AcceptTerms,
            ),
            (
                400,
                r#"{"error":"Invalid verification code","code":"verification_code_invalid"}"#,
                Answer::Failed(E::WrongCode, None),
            ),
            (
                400,
                r#"{"error":"Verification code expired","code":"verification_code_expired"}"#,
                Answer::Failed(E::CodeExpired, None),
            ),
            (
                409,
                r#"{"error":"Choose a username first.","code":"needs_username"}"#,
                Answer::Failed(E::FinishInBrowser, None),
            ),
            (
                409,
                r#"{"error":"Unable to register"}"#,
                Answer::Failed(E::AccountExists, None),
            ),
            (
                400,
                r#"{"error":"Password must be at least 8 characters"}"#,
                Answer::Failed(
                    E::Invalid,
                    Some("Password must be at least 8 characters".into()),
                ),
            ),
            (
                401,
                r#"{"error":"Invalid email or password"}"#,
                Answer::Failed(E::WrongCredentials, None),
            ),
            (
                403,
                r#"{"error":"Account is banned"}"#,
                Answer::Failed(E::Blocked, None),
            ),
            (
                429,
                r#"{"error":"Try again in 15 minutes."}"#,
                Answer::Failed(E::TooManyAttempts, Some("Try again in 15 minutes.".into())),
            ),
            (502, "<html>", Answer::Failed(E::Failed, None)),
        ];
        for (status, json, want) in cases {
            assert_eq!(refusal(status, &body(json)), want, "{status} {json}");
        }
    }

    #[test]
    fn tells_a_wrong_2fa_code_from_an_expired_challenge() {
        assert_eq!(
            two_factor_refusal(401, &body(r#"{"error":"Invalid verification code"}"#)),
            SignInError::WrongCode
        );
        assert_eq!(
            two_factor_refusal(401, &body(r#"{"error":"TOTP code already used"}"#)),
            SignInError::WrongCode
        );
        assert_eq!(
            two_factor_refusal(
                401,
                &body(r#"{"error":"2FA challenge expired - sign in again"}"#)
            ),
            SignInError::Expired
        );
        assert_eq!(
            two_factor_refusal(401, &body(r#"{"error":"Session no longer valid"}"#)),
            SignInError::Expired
        );
        assert_eq!(two_factor_refusal(429, b""), SignInError::TooManyAttempts);
    }

    #[test]
    fn a_step_without_a_waiting_sign_in_asks_to_start_again() {
        let account = Account::default();
        assert_eq!(account.verify_email("123456"), failed(SignInError::Expired));
        assert_eq!(account.accept_terms(), failed(SignInError::Expired));
        assert_eq!(
            account.two_factor("123456", false),
            failed(SignInError::Expired)
        );
        assert!(account.resend_code().is_err());
    }

    #[test]
    fn forgets_the_password_after_the_timeout() {
        let account = Account::default();
        let since = Instant::now()
            .checked_sub(PENDING_TIMEOUT + Duration::from_secs(1))
            .unwrap();
        account.keep_pending(Pending::Credentials {
            email: "a@b.dk".into(),
            password: "secret".into(),
            since,
        });
        assert_eq!(account.verify_email("123456"), failed(SignInError::Expired));
        assert!(lock(&account).pending.is_none());
    }

    #[test]
    fn steps_reach_the_ui_tagged() {
        let step = SignInStep::VerifyEmail {
            email: "a@b.dk".into(),
        };
        assert_eq!(
            serde_json::to_string(&step).unwrap(),
            r#"{"step":"verify_email","email":"a@b.dk"}"#
        );
        let step = failed(SignInError::WrongCredentials);
        assert_eq!(
            serde_json::to_string(&step).unwrap(),
            r#"{"step":"failed","reason":"wrong_credentials","message":null}"#
        );
    }
}
