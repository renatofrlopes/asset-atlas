//! The MCP server that lets AI agents use the library. It runs inside the app, on this computer
//! only, and only while the user has it switched on.
pub mod look;
pub mod tools;

use crate::state::AppState;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// Tried first. Clients store the address, so it stays the same once it has worked.
const DEFAULT_PORT: u16 = 48620;
const ACCESS_FILE: &str = "mcp.json";

/// Reaches the app's state: through the app handle, or directly in tests.
pub trait Host: Send + Sync + 'static {
    fn app_state(&self) -> &AppState;
}

impl Host for AppHandle {
    fn app_state(&self) -> &AppState {
        self.state::<AppState>().inner()
    }
}

/// How clients reach the server. Kept in its own file, readable only by the user, because it
/// holds the token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Access {
    pub port: u16,
    pub token: String,
}

fn new_token() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| format!("Couldn't make a token: {e}"))?;
    Ok(format!("aa_{}", hex::encode(b)))
}

impl Access {
    /// The saved access, or a new one (not saved yet).
    fn load(dir: &Path) -> Result<Access, String> {
        let saved = std::fs::read_to_string(dir.join(ACCESS_FILE))
            .ok()
            .and_then(|s| serde_json::from_str::<Access>(&s).ok())
            .filter(|a| a.port != 0 && !a.token.is_empty());
        match saved {
            Some(a) => Ok(a),
            None => Ok(Access {
                port: DEFAULT_PORT,
                token: new_token()?,
            }),
        }
    }

    fn save(&self, dir: &Path) -> std::io::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{ACCESS_FILE}.tmp"));
        // The mode below only applies to a new file.
        let _ = std::fs::remove_file(&tmp);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        o.open(&tmp)?.write_all(&serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, dir.join(ACCESS_FILE))
    }
}

struct Running {
    access: Access,
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl Running {
    async fn stop(self) {
        self.stop.cancel();
        let abort = self.task.abort_handle();
        if tokio::time::timeout(std::time::Duration::from_secs(2), self.task)
            .await
            .is_err()
        {
            abort.abort();
        }
    }
}

/// The server and what it needs between requests.
#[derive(Default)]
pub struct Agents {
    running: tokio::sync::Mutex<Option<Running>>,
    /// Why the server isn't running although it's switched on.
    error: std::sync::Mutex<Option<String>>,
    pub(crate) manifests: look::ManifestReads,
}

/// Compares without stopping at the first difference, so timing says nothing about the token.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn has_token(headers: &axum::http::HeaderMap, token: &str) -> bool {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .is_some_and(|(scheme, t)| {
            scheme.eq_ignore_ascii_case("bearer") && same(t.trim().as_bytes(), token.as_bytes())
        })
}

fn serve(host: Arc<dyn Host>, listener: TcpListener, access: Access) -> Running {
    use axum::{
        extract::Request,
        http::{StatusCode, header},
        middleware::{Next, from_fn},
        response::IntoResponse,
    };
    let stop = CancellationToken::new();
    // No sessions: each request stands alone, so clients keep working when the app restarts.
    // rmcp refuses other Host names by default (DNS rebinding); any browser Origin is refused too.
    let service = StreamableHttpService::new(
        move || Ok(tools::Tools::new(host.clone())),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .enforce_origin_validation()
            .with_max_request_body_bytes(256 * 1024)
            .with_cancellation_token(stop.child_token()),
    );
    let (token, off) = (access.token.clone(), stop.clone());
    let guard = from_fn(move |req: Request, next: Next| {
        let (ok, off) = (has_token(req.headers(), &token), off.clone());
        async move {
            if !ok {
                return (
                    StatusCode::UNAUTHORIZED,
                    [(header::WWW_AUTHENTICATE, "Bearer")],
                    "Missing or wrong token. Copy it from Asset Atlas: Agents.",
                )
                    .into_response();
            }
            tokio::select! {
                _ = off.cancelled() => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                r = next.run(req) => r,
            }
        }
    });
    let router = axum::Router::new()
        .route_service("/mcp", service)
        .layer(guard);
    let off = stop.clone();
    let task = tokio::spawn(async move {
        let done = axum::serve(listener, router).with_graceful_shutdown(off.cancelled_owned());
        if let Err(e) = done.await {
            log::error!("agent server stopped: {e}");
        }
    });
    Running { access, stop, task }
}

/// Starts the server. With `may_move`, a taken port is replaced by a free one; otherwise the
/// address clients were given has to work.
async fn start(host: Arc<dyn Host>, may_move: bool) -> Result<Running, String> {
    let dir = host.app_state().data_dir.clone();
    let mut access = Access::load(&dir)?;
    let listener = match TcpListener::bind(("127.0.0.1", access.port)).await {
        Ok(l) => l,
        Err(_) if may_move => TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| format!("Couldn't start the agent server: {e}"))?,
        Err(e) => {
            return Err(format!(
                "Port {} is in use, so agents can't connect ({e}). Switch agent access off and on to use another port.",
                access.port
            ));
        }
    };
    access.port = listener.local_addr().map_err(|e| e.to_string())?.port();
    access
        .save(&dir)
        .map_err(|e| format!("Couldn't save the agent settings: {e}"))?;
    Ok(serve(host, listener, access))
}

/// What the Agents dialog shows.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsView {
    pub enabled: bool,
    /// Set while the server runs.
    pub url: Option<String>,
    pub token: Option<String>,
    pub error: Option<String>,
}

impl Agents {
    fn view(&self, state: &AppState, running: Option<&Running>) -> AgentsView {
        AgentsView {
            enabled: state.config.lock().unwrap().agents_look,
            url: running.map(|r| format!("http://127.0.0.1:{}/mcp", r.access.port)),
            token: running.map(|r| r.access.token.clone()),
            error: self.error.lock().unwrap().clone(),
        }
    }

    /// Stops the server, then starts it again if it's switched on.
    async fn restart(host: Arc<dyn Host>, may_move: bool) -> AgentsView {
        let state = host.app_state();
        let me = &state.agents;
        let mut running = me.running.lock().await;
        if let Some(r) = running.take() {
            r.stop().await;
        }
        let enabled = state.config.lock().unwrap().agents_look;
        let mut error = None;
        if enabled {
            match start(host.clone(), may_move).await {
                Ok(r) => *running = Some(r),
                Err(e) => {
                    log::error!("{e}");
                    error = Some(e);
                }
            }
        }
        *me.error.lock().unwrap() = error;
        me.view(state, running.as_ref())
    }
}

// ───────────────────────── Tauri integration ─────────────────────────

pub fn start_if_enabled(app: &AppHandle) {
    if app.state::<AppState>().config.lock().unwrap().agents_look {
        let host: Arc<dyn Host> = Arc::new(app.clone());
        tauri::async_runtime::spawn(async move {
            Agents::restart(host, false).await;
        });
    }
}

#[tauri::command]
pub async fn get_agents(app: AppHandle) -> Result<AgentsView, String> {
    let state = app.app_state();
    let running = state.agents.running.lock().await;
    Ok(state.agents.view(state, running.as_ref()))
}

/// Switches agent access on or off.
#[tauri::command]
pub async fn set_agents(app: AppHandle, enabled: bool) -> Result<AgentsView, String> {
    {
        let state = app.app_state();
        let mut cfg = state.config.lock().unwrap();
        cfg.agents_look = enabled;
        cfg.save(&state.data_dir).map_err(|e| e.to_string())?;
    }
    Ok(Agents::restart(Arc::new(app), true).await)
}

/// Replaces the token: every client set up with the old one is shut out.
#[tauri::command]
pub async fn new_agent_token(app: AppHandle) -> Result<AgentsView, String> {
    let dir = app.app_state().data_dir.clone();
    let mut access = Access::load(&dir)?;
    access.token = new_token()?;
    access.save(&dir).map_err(|e| e.to_string())?;
    Ok(Agents::restart(Arc::new(app), false).await)
}

#[cfg(test)]
mod tests;
