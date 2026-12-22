//! Epic login: authorization-code capture and session persistence.
use crate::error::AppError;
use egs_api::api::error::EpicAPIError;
use egs_api::api::types::account::UserData;

pub const LOGIN_URL: &str = "https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode";
const KEYRING_SERVICE: &str = "fab-multi-downloader";
const KEYRING_USER: &str = "epic-session";

/// Extracts the authorization code from the redirect page body
/// (`{"authorizationCode": "..."}`) or a bare 32-hex code.
pub fn extract_auth_code(body: &str) -> Option<String> {
    let t = body.trim();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
        return v
            .get("authorizationCode")
            .and_then(|c| c.as_str())
            .filter(|c| !c.is_empty())
            .map(str::to_string);
    }
    (t.len() == 32 && t.chars().all(|c| c.is_ascii_hexdigit())).then(|| t.to_string())
}

/// Serializes only what is needed to resume a session via refresh token.
pub fn slim_session(u: &UserData) -> String {
    const KEEP: [&str; 4] = [
        "refresh_token",
        "refresh_expires_at",
        "account_id",
        "displayName",
    ];
    let mut v = serde_json::to_value(u).unwrap_or_default();
    if let Some(obj) = v.as_object_mut() {
        obj.retain(|k, val| KEEP.contains(&k.as_str()) && !val.is_null());
    }
    v.to_string()
}

pub fn restore_session(json: &str) -> Option<UserData> {
    let u: UserData = serde_json::from_str(json).ok()?;
    u.refresh_token().is_some().then_some(u)
}

/// Whether a refresh worked, was refused, or couldn't be asked. `code` is the error code Epic sent.
fn check_login(res: &Result<bool, EpicAPIError>, code: Option<&str>) -> Result<(), AppError> {
    match res {
        Ok(true) => Ok(()),
        // Nothing was sent: the refresh token is missing or has expired.
        Ok(false) | Err(EpicAPIError::InvalidCredentials) => Err(AppError::NotLoggedIn),
        Err(EpicAPIError::APIError(_)) => {
            let busy = ["throttled", "server_error", "unavailable", "timeout"];
            match code {
                Some(c) if !busy.iter().any(|b| c.contains(b)) => Err(AppError::NotLoggedIn),
                _ => Err(AppError::EpicUnavailable),
            }
        }
        Err(_) => Err(AppError::EpicUnavailable),
    }
}

pub trait SessionStore: Send + Sync {
    fn load(&self) -> Option<String>;
    fn save(&self, json: &str) -> Result<(), String>;
    fn clear(&self);
}

pub const KEYCHAIN_WARNING: &str =
    "Couldn't save your sign-in to the system keychain, so you'll need to sign in again next time.";

/// Saves the session; returns the message to show the user when it couldn't be saved
/// (the session still works until the app closes).
pub fn persist_session(store: &dyn SessionStore, json: &str) -> Option<&'static str> {
    match store.save(json) {
        Ok(()) => None,
        Err(e) => {
            log::error!("failed to store session: {e}");
            Some(KEYCHAIN_WARNING)
        }
    }
}

pub struct KeyringStore;

impl SessionStore for KeyringStore {
    fn load(&self) -> Option<String> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
            .ok()?
            .get_password()
            .ok()
    }
    fn save(&self, json: &str) -> Result<(), String> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
            .and_then(|e| e.set_password(json))
            .map_err(|e| e.to_string())
    }
    fn clear(&self) {
        if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(test)]
mod persist_tests {
    use super::*;

    struct Store(bool);
    impl SessionStore for Store {
        fn load(&self) -> Option<String> {
            None
        }
        fn save(&self, _json: &str) -> Result<(), String> {
            if self.0 {
                Ok(())
            } else {
                Err("no secret service".into())
            }
        }
        fn clear(&self) {}
    }

    #[test]
    fn persist_session_reports_failure() {
        assert_eq!(
            persist_session(&Store(false), "{}"),
            Some(
                "Couldn't save your sign-in to the system keychain, so you'll need to sign in again next time."
            )
        );
    }

    #[test]
    fn persist_session_ok() {
        assert_eq!(persist_session(&Store(true), "{}"), None);
    }
}

#[cfg(test)]
mod capture_tests {
    #[test]
    fn capture_script_only_trusts_epic_login_host() {
        let s = super::CAPTURE_SCRIPT;
        assert!(
            !s.contains("endsWith('epicgames.com')"),
            "matches evilepicgames.com"
        );
        assert!(s.contains("location.hostname !== 'www.epicgames.com'"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_code_from_redirect_json() {
        assert_eq!(
            extract_auth_code(r#"{"redirectUrl":"x","authorizationCode":"abc123","sid":null}"#),
            Some("abc123".into())
        );
    }

    #[test]
    fn only_a_refusal_ends_the_session() {
        let refused = || Err(EpicAPIError::APIError("no".into()));
        let code = |c| check_login(&refused(), c);
        assert_eq!(check_login(&Ok(true), None), Ok(()));
        assert_eq!(check_login(&Ok(false), None), Err(AppError::NotLoggedIn));
        assert_eq!(
            code(Some(
                "errors.com.epicgames.account.auth_token.invalid_refresh_token"
            )),
            Err(AppError::NotLoggedIn)
        );
        let kept = Err(AppError::EpicUnavailable);
        assert_eq!(code(Some("errors.com.epicgames.common.throttled")), kept);
        assert_eq!(code(Some("errors.com.epicgames.common.server_error")), kept);
        assert_eq!(code(None), kept);
        assert_eq!(check_login(&Err(EpicAPIError::Server), None), kept);
        // A Cloudflare or proxy page instead of JSON.
        let page = Err(EpicAPIError::DeserializationError("html".into()));
        assert_eq!(check_login(&page, None), kept);
    }

    #[test]
    fn extract_code_rejects_null() {
        assert_eq!(
            extract_auth_code(r#"{"redirectUrl":"x","authorizationCode":null}"#),
            None
        );
        assert_eq!(extract_auth_code("hello"), None);
    }

    #[test]
    fn extract_code_bare_hex() {
        assert_eq!(
            extract_auth_code("  0123456789abcdef0123456789ABCDEF\n"),
            Some("0123456789abcdef0123456789ABCDEF".into())
        );
    }

    #[test]
    fn session_roundtrip_keeps_refresh_drops_access() {
        let big = "x".repeat(1500);
        let full: UserData = serde_json::from_value(serde_json::json!({
            "access_token": big,
            "refresh_token": "r-tok",
            "refresh_expires_at": "2030-01-01T00:00:00Z",
            "account_id": "acc",
            "displayName": "player"
        }))
        .unwrap();
        let s = slim_session(&full);
        assert!(s.len() < 2560);
        assert!(!s.contains(&big));
        let back = restore_session(&s).unwrap();
        assert_eq!(back.refresh_token(), Some("r-tok"));
        assert_eq!(back.account_id.as_deref(), Some("acc"));
        assert_eq!(back.display_name.as_deref(), Some("player"));
        assert!(back.refresh_expires_at.is_some());
        assert_eq!(restore_session("garbage"), None);
    }
}

// ───────────────────────── Tauri commands ─────────────────────────

use crate::state::AppState;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

const CAPTURE_HOST: &str = "fabmd.localhost";
const CAPTURE_SCRIPT: &str = r#"(function () {
  if (location.hostname !== 'www.epicgames.com' || !location.pathname.startsWith('/id/api/redirect')) return;
  var go = function () {
    try {
      var j = JSON.parse(document.body.innerText);
      if (j && j.authorizationCode) location.href = 'https://fabmd.localhost/code?c=' + encodeURIComponent(j.authorizationCode);
    } catch (e) {}
  };
  if (document.readyState !== 'loading') go(); else document.addEventListener('DOMContentLoaded', go);
})();"#;

fn display_name(u: &UserData) -> String {
    u.display_name.clone().unwrap_or_else(|| "Epic user".into())
}

/// Returns the display name when a session is active, restoring it from the store if needed.
#[tauri::command]
pub async fn auth_status(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let mut egs = state.egs.lock().await;
    if egs.is_logged_in() {
        return Ok(Some(display_name(&egs.user_details())));
    }
    let Some(saved) = state.session.load().and_then(|s| restore_session(&s)) else {
        return Ok(None);
    };
    egs.set_user_details(saved);
    match refresh(&state, &mut egs).await {
        Ok(()) => Ok(Some(display_name(&egs.user_details()))),
        Err(AppError::NotLoggedIn) => {
            state.session.clear();
            Ok(None)
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Refreshes the access token and saves the new refresh token. `NotLoggedIn` only when Epic
/// says the session is over; `EpicUnavailable` when it couldn't be asked.
async fn refresh(state: &AppState, egs: &mut egs_api::EpicGames) -> Result<(), AppError> {
    let res = egs.try_login().await;
    let refused = matches!(res, Err(EpicAPIError::APIError(_)));
    let checked = check_login(&res, egs.user_details().error_code.as_deref());
    match &checked {
        Ok(()) => {
            persist_session(state.session.as_ref(), &slim_session(&egs.user_details()));
        }
        Err(AppError::NotLoggedIn) => *egs = egs_api::EpicGames::new(),
        // egs-api keeps an error it was sent and reports it again after a later success, so start
        // a new client. The sign-in moves over: without a keychain this is its only copy.
        Err(_) if refused => {
            let kept = restore_session(&slim_session(&egs.user_details()));
            *egs = egs_api::EpicGames::new();
            if let Some(u) = kept {
                egs.set_user_details(u);
            }
        }
        Err(_) => {}
    }
    checked
}

pub async fn complete_login(app: &AppHandle, code: String) -> Result<String, String> {
    let state = app.state::<AppState>();
    let mut egs = state.egs.lock().await;
    match egs.try_auth_code(None, Some(code)).await {
        Ok(true) => {
            let u = egs.user_details();
            let warning = persist_session(state.session.as_ref(), &slim_session(&u));
            let name = display_name(&u);
            let _ = app.emit("auth-changed", Some(name.clone()));
            if let Some(w) = warning {
                let _ = app.emit("auth-warning", w);
            }
            Ok(name)
        }
        Ok(false) => {
            Err("Epic rejected the authorization code. Codes expire quickly; get a new one.".into())
        }
        Err(e) => Err(format!("Login failed: {e}")),
    }
}

#[tauri::command]
pub async fn submit_auth_code(app: AppHandle, code: String) -> Result<String, String> {
    let code = extract_auth_code(&code).ok_or("That doesn't look like an authorization code.")?;
    complete_login(&app, code).await
}

#[tauri::command]
pub async fn open_login_window(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("epic-login") {
        let _ = w.set_focus();
        return Ok(());
    }
    let handle = app.clone();
    WebviewWindowBuilder::new(
        &app,
        "epic-login",
        WebviewUrl::External(LOGIN_URL.parse().unwrap()),
    )
    .title("Sign in to Epic Games")
    .inner_size(520.0, 760.0)
    .initialization_script(CAPTURE_SCRIPT)
    .on_navigation(move |url| {
        if url.host_str() != Some(CAPTURE_HOST) {
            return true;
        }
        let code = url
            .query_pairs()
            .find(|(k, _)| k == "c")
            .map(|(_, v)| v.to_string());
        let h = handle.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(w) = h.get_webview_window("epic-login") {
                let _ = w.close();
            }
            let res = match code {
                Some(c) => complete_login(&h, c).await.map(|_| ()),
                None => Err("No authorization code found.".into()),
            };
            if let Err(e) = res {
                let _ = h.emit("auth-error", e);
            }
        });
        false
    })
    .build()
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn logout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut egs = state.egs.lock().await;
    let _ = egs.logout().await;
    *egs = egs_api::EpicGames::new();
    state.session.clear();
    let _ = app.emit("auth-changed", None::<String>);
    Ok(())
}

/// Makes sure the access token is valid, refreshing it if needed.
pub async fn ensure_session(
    state: &AppState,
    egs: &mut egs_api::EpicGames,
) -> Result<String, AppError> {
    if !egs.is_logged_in() {
        if egs.user_details().refresh_token().is_none() {
            let saved = state.session.load().and_then(|s| restore_session(&s));
            egs.set_user_details(saved.ok_or(AppError::NotLoggedIn)?);
        }
        refresh(state, egs).await?;
    }
    egs.user_details().account_id.ok_or(AppError::NotLoggedIn)
}
