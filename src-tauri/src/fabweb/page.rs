//! The hidden fab.com window, and the bridge that carries request results back to the app.
pub use super::{FabError, FabResponse};
use base64::Engine as _;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::oneshot;

/// The page reports results by navigating here; the navigation is cancelled by the app.
pub const BRIDGE_HOST: &str = "assetatlas-bridge.invalid";

/// fab.com paths the app may request (prefixes). Everything else is refused.
const ALLOWED: [&str; 4] = ["/i/listings/", "/i/users/", "/i/layouts/", "/i/csrf"];

/// True for a same-site fab.com path on the allow-list.
pub fn allowed(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains("..")
        && !path.contains('\\')
        && ALLOWED.iter().any(|a| path.starts_with(a))
}

type Reply = Result<FabResponse, FabError>;

struct Pending {
    tx: Option<oneshot::Sender<Reply>>,
    chunks: BTreeMap<usize, Vec<u8>>,
}

/// Matches results coming back from the page to the requests the app issued.
/// Ids are unpredictable, and results for ids the app isn't waiting on are dropped.
pub struct Bridge {
    counter: AtomicU64,
    seed: std::collections::hash_map::RandomState,
    pending: Mutex<HashMap<u64, Pending>>,
}

impl Default for Bridge {
    fn default() -> Self {
        Bridge {
            counter: AtomicU64::new(0),
            seed: std::collections::hash_map::RandomState::new(),
            pending: Mutex::new(HashMap::new()),
        }
    }
}

impl Bridge {
    /// A fresh request id and the receiver its result arrives on.
    pub fn issue(&self) -> (u64, oneshot::Receiver<Reply>) {
        let mut h = self.seed.build_hasher();
        h.write_u64(self.counter.fetch_add(1, Ordering::Relaxed));
        let id = h.finish() >> 11; // fits a JS number exactly
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(
            id,
            Pending {
                tx: Some(tx),
                chunks: BTreeMap::new(),
            },
        );
        (id, rx)
    }

    /// Handles a navigation to the bridge host. Returns false for any other URL (let it through).
    pub fn deliver(&self, url: &url::Url) -> bool {
        if url.host_str() != Some(BRIDGE_HOST) {
            return false;
        }
        let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let num = |k: &str| q.get(k).and_then(|v| v.parse::<u64>().ok());
        let (Some(id), Some(seq), Some(n), Some(status)) =
            (num("id"), num("seq"), num("n"), num("status"))
        else {
            return true;
        };
        let Some(data) = q.get("d").and_then(|d| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(d)
                .ok()
        }) else {
            return true;
        };
        let mut map = self.pending.lock().unwrap();
        let Some(p) = map.get_mut(&id) else {
            return true;
        };
        if n == 0 || seq >= n || n > 4096 {
            return true;
        }
        p.chunks.insert(seq as usize, data);
        if p.chunks.len() == n as usize {
            let mut p = map.remove(&id).unwrap();
            let bytes: Vec<u8> = std::mem::take(&mut p.chunks)
                .into_values()
                .flatten()
                .collect();
            let body = String::from_utf8_lossy(&bytes).into_owned();
            if let Some(tx) = p.tx.take() {
                let _ = tx.send(Ok(FabResponse {
                    status: status as u16,
                    body,
                }));
            }
        }
        true
    }

    /// Waits for request `id`; on timeout the request is forgotten.
    pub async fn wait(&self, id: u64, rx: oneshot::Receiver<Reply>, timeout: Duration) -> Reply {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(FabError::Other("fab.com page closed".into())),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(FabError::Timeout)
            }
        }
    }

    #[cfg(test)]
    fn pending_is_empty(&self) -> bool {
        self.pending.lock().unwrap().is_empty()
    }
}

// ───────────────────────── the window ─────────────────────────

use futures::future::BoxFuture;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Makes requests to fab.com. The real one runs them in the fab.com page; tests use fakes.
pub trait Requester: Send + Sync {
    fn request<'a>(
        &'a self,
        method: &'a str,
        path: &'a str,
        body: Option<String>,
    ) -> BoxFuture<'a, Result<FabResponse, FabError>>;
}

pub const WINDOW: &str = "fab-web";
const HOME: &str = "https://www.fab.com/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// base64 characters per bridge navigation (a multiple of 4, well under URL limits).
const CHUNK: usize = 200_000;

/// The hidden fab.com page. Requests run one at a time.
pub struct FabPage {
    app: AppHandle,
    bridge: Arc<Bridge>,
    ready: Arc<AtomicBool>,
    gate: tokio::sync::Mutex<()>,
    profile: Option<std::path::PathBuf>,
}

impl FabPage {
    /// `profile`: a separate browser data folder, or `None` for the app's own.
    pub fn new(app: AppHandle, profile: Option<std::path::PathBuf>) -> Arc<FabPage> {
        Arc::new(FabPage {
            app,
            bridge: Arc::new(Bridge::default()),
            ready: Arc::new(AtomicBool::new(false)),
            gate: tokio::sync::Mutex::new(()),
            profile,
        })
    }

    fn window(&self) -> Result<WebviewWindow, FabError> {
        if let Some(w) = self.app.get_webview_window(WINDOW) {
            return Ok(w);
        }
        self.ready.store(false, Ordering::SeqCst);
        let (bridge, ready) = (self.bridge.clone(), self.ready.clone());
        let mut b = WebviewWindowBuilder::new(
            &self.app,
            WINDOW,
            WebviewUrl::External(HOME.parse().unwrap()),
        )
        .title("fab.com")
        .inner_size(1100.0, 800.0)
        .visible(false)
        .on_navigation(move |url| !bridge.deliver(url))
        .on_page_load(move |_, p| {
            if matches!(p.event(), tauri::webview::PageLoadEvent::Finished)
                && p.url().host_str() == Some("www.fab.com")
            {
                ready.store(true, Ordering::SeqCst);
            }
        });
        if let Some(dir) = &self.profile {
            b = b.data_directory(dir.clone());
        }
        b.build().map_err(|e| FabError::Other(e.to_string()))
    }

    /// Shows the page so the user can act there (sign in, a human check).
    pub fn show(&self, title: &str) -> Result<(), FabError> {
        let w = self.window()?;
        let _ = w.set_title(title);
        let _ = w.show();
        let _ = w.set_focus();
        Ok(())
    }

    pub fn hide(&self) {
        if let Some(w) = self.app.get_webview_window(WINDOW) {
            let _ = w.hide();
        }
    }

    pub fn close(&self) {
        if let Some(w) = self.app.get_webview_window(WINDOW) {
            let _ = w.close();
        }
    }

    async fn run(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<FabResponse, FabError> {
        if !allowed(path) || !matches!(method, "GET" | "POST") {
            return Err(FabError::NotAllowed(path.to_string()));
        }
        let _one = self.gate.lock().await;
        let w = self.window()?;
        let start = std::time::Instant::now();
        while !self.ready.load(Ordering::SeqCst) {
            if start.elapsed() > REQUEST_TIMEOUT {
                return Err(FabError::Timeout);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (id, rx) = self.bridge.issue();
        w.eval(request_script(id, method, path, body.as_deref()))
            .map_err(|e| FabError::Other(e.to_string()))?;
        self.bridge.wait(id, rx, REQUEST_TIMEOUT).await
    }
}

impl Requester for FabPage {
    fn request<'a>(
        &'a self,
        method: &'a str,
        path: &'a str,
        body: Option<String>,
    ) -> BoxFuture<'a, Result<FabResponse, FabError>> {
        Box::pin(self.run(method, path, body))
    }
}

/// The script run in the fab.com page for one request: fetch with the page's cookies (and the
/// CSRF header on POST), then report status and body to the bridge in base64url chunks.
fn request_script(id: u64, method: &str, path: &str, body: Option<&str>) -> String {
    let js = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let body = body.map_or("undefined".to_string(), js);
    format!(
        r#"(async () => {{
  const id = {id}, method = {method}, path = {path}, body = {body};
  let status = 0, bytes;
  try {{
    const h = {{ Accept: "application/json" }};
    if (method !== "GET") {{
      const m = document.cookie.match(/(?:^|; )fab_csrftoken=([^;]+)/);
      if (m) h["X-CsrfToken"] = decodeURIComponent(m[1]);
      if (body !== undefined)
        h["Content-Type"] = body.startsWith("{{") ? "application/json" : "application/x-www-form-urlencoded";
    }}
    const r = await fetch(path, {{ method, body, headers: h, credentials: "include" }});
    status = r.status;
    bytes = new Uint8Array(await r.arrayBuffer());
  }} catch (e) {{
    bytes = new TextEncoder().encode(String(e));
  }}
  let bin = "";
  for (let i = 0; i < bytes.length; i += 32768) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 32768));
  const b64 = btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  const n = Math.max(1, Math.ceil(b64.length / {CHUNK}));
  for (let i = 0; i < n; i++) {{
    location.href = "https://{BRIDGE_HOST}/r?id=" + id + "&seq=" + i + "&n=" + n + "&status=" + status + "&d=" + b64.slice(i * {CHUNK}, (i + 1) * {CHUNK});
    await new Promise((res) => setTimeout(res, 30));
  }}
}})();"#,
        method = js(method),
        path = js(path),
    )
}

/// The app's fab.com page, created on first use. It keeps its own browser storage (`fab-web` in
/// the app's data folder), apart from the Epic login window's, so the fab.com sign-in is the
/// user's own step. Debug builds may point it elsewhere with `ASSETATLAS_FAB_PROFILE`.
pub async fn shared(app: &AppHandle) -> Arc<FabPage> {
    let state = app.state::<crate::state::AppState>();
    let mut slot = state.fab.lock().await;
    slot.get_or_insert_with(|| {
        let custom = if cfg!(debug_assertions) {
            std::env::var_os("ASSETATLAS_FAB_PROFILE").map(std::path::PathBuf::from)
        } else {
            None
        };
        let profile = custom.unwrap_or_else(|| state.data_dir.join("fab-web"));
        FabPage::new(app.clone(), Some(profile))
    })
    .clone()
}

/// Shows the fab.com page so the user can sign in (or answer a human check) there.
#[tauri::command]
pub async fn fab_show(app: AppHandle) -> Result<(), String> {
    shared(&app)
        .await
        .show("fab.com — sign in, then close this window")
        .map_err(|e| e.to_string())
}

/// Development aid: a GET through the fab.com page (debug builds only).
#[tauri::command]
pub async fn fab_debug_get(app: AppHandle, path: String) -> Result<(u16, String), String> {
    if !cfg!(debug_assertions) {
        return Err("Not available.".into());
    }
    let page = shared(&app).await;
    page.request("GET", &path, None)
        .await
        .map(|r| (r.status, r.body))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn url(id: u64, seq: usize, n: usize, status: u16, data: &str) -> url::Url {
        let d = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data);
        url::Url::parse(&format!(
            "https://{BRIDGE_HOST}/r?id={id}&seq={seq}&n={n}&status={status}&d={d}"
        ))
        .unwrap()
    }

    #[tokio::test]
    async fn bridge_delivers_single_chunk() {
        let b = Bridge::default();
        let (id, rx) = b.issue();
        assert!(b.deliver(&url(id, 0, 1, 200, r#"{"a":1}"#)));
        let r = b.wait(id, rx, Duration::from_secs(1)).await.unwrap();
        assert_eq!((r.status, r.body.as_str()), (200, r#"{"a":1}"#));
    }

    #[tokio::test]
    async fn bridge_reassembles_chunks() {
        let b = Bridge::default();
        let (id, rx) = b.issue();
        for (seq, part) in [(2, "c"), (0, "aé"), (1, "b")] {
            assert!(b.deliver(&url(id, seq, 3, 200, part)));
        }
        let r = b.wait(id, rx, Duration::from_secs(1)).await.unwrap();
        assert_eq!(r.body, "aébc");
    }

    #[tokio::test]
    async fn bridge_joins_bytes_split_inside_a_character() {
        // "é" is two bytes in UTF-8; the page splits the base64 of the bytes, not the text
        let bytes = "aé".as_bytes();
        let enc = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let b = Bridge::default();
        let (id, rx) = b.issue();
        for (seq, part) in [(0, &bytes[..2]), (1, &bytes[2..])] {
            let u = format!(
                "https://{BRIDGE_HOST}/r?id={id}&seq={seq}&n=2&status=200&d={}",
                enc(part)
            );
            assert!(b.deliver(&url::Url::parse(&u).unwrap()));
        }
        assert_eq!(
            b.wait(id, rx, Duration::from_secs(1)).await.unwrap().body,
            "aé"
        );
    }

    #[tokio::test]
    async fn bridge_ignores_unknown_ids() {
        let b = Bridge::default();
        let (id, rx) = b.issue();
        assert!(b.deliver(&url(id ^ 0x5555, 0, 1, 200, "forged")));
        assert!(b.deliver(&url(id, 0, 1, 200, "real")));
        assert_eq!(
            b.wait(id, rx, Duration::from_secs(1)).await.unwrap().body,
            "real"
        );
        // a late or replayed result for a finished id is ignored too
        assert!(b.deliver(&url(id, 0, 1, 200, "again")));
    }

    #[tokio::test]
    async fn bridge_missing_chunk_times_out() {
        let b = Bridge::default();
        let (id, rx) = b.issue();
        b.deliver(&url(id, 0, 2, 200, "half"));
        let r = b.wait(id, rx, Duration::from_millis(50)).await;
        assert!(matches!(r, Err(FabError::Timeout)), "{r:?}");
        assert!(b.pending_is_empty());
    }

    #[test]
    fn issued_ids_are_not_sequential() {
        let b = Bridge::default();
        let (a, _ra) = b.issue();
        let (c, _rc) = b.issue();
        assert_ne!(a + 1, c);
    }

    #[test]
    fn non_bridge_urls_pass_through() {
        let b = Bridge::default();
        assert!(!b.deliver(&url::Url::parse("https://www.fab.com/x?id=1").unwrap()));
    }

    #[test]
    fn allowed_rejects_other_paths() {
        assert!(allowed("/i/listings/search?q=a"));
        assert!(allowed("/i/users/context"));
        assert!(!allowed("/e/accounts/x/ue/library"));
        assert!(!allowed("https://evil.example/i/listings"));
        assert!(!allowed("//evil.example/i/listings"));
        assert!(!allowed("/i/../e/accounts"));
        assert!(!allowed("i/listings"));
    }
}
