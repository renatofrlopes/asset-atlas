//! The app started with `--mcp`: a small process without a window that AI agents run as a command.
//! It describes the tools itself and passes each call on to the running app, which it starts when
//! a call needs it. It holds no state of its own, so there is still only one app.
use super::{Access, tools};
use crate::config::Config;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt, model::*, service::RequestContext};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

pub const FLAG: &str = "--mcp";

/// Clients often give a call 60 s, and tools wait up to 45 s themselves.
const START_WAIT: Duration = Duration::from_secs(14);
/// An app that was open this recently was closed by the user: don't bring it back.
const CLOSED: Duration = Duration::from_secs(10 * 60);
const CALL_TIMEOUT: Duration = Duration::from_secs(120);

const OFF: &str = "Agent access is switched off. Ask the user to open Asset Atlas and switch it on \
under Agents (top right).";
const NOT_OPEN: &str = "Asset Atlas was closed. Ask the user to open it, then try again.";
const STARTING: &str = "Asset Atlas is starting, or can't be reached. Try again in a few seconds. \
If this goes on, ask the user to open Asset Atlas and look under Agents (top right).";
const STRANGER: &str = "Asset Atlas didn't answer as expected. Ask the user to switch agent access \
off and on in Asset Atlas, under Agents (top right).";

type Start = Box<dyn Fn() -> Result<(), String> + Send + Sync>;

pub struct Bridge {
    dir: PathBuf,
    http: reqwest::Client,
    start: Start,
    /// When the app last answered.
    seen: Mutex<Option<Instant>>,
    /// Held while starting the app, so calls side by side start it once.
    starting: tokio::sync::Mutex<()>,
}

enum Failed {
    /// Nothing listens, so the call didn't reach the app and can be sent again.
    NoApp,
    Other(String),
}

impl Bridge {
    pub fn new(dir: PathBuf, start: Start) -> Result<Bridge, String> {
        // Straight to this computer, whatever proxy the client is set up with.
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(CALL_TIMEOUT)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Bridge {
            dir,
            http,
            start,
            seen: Mutex::default(),
            starting: Default::default(),
        })
    }

    /// Passes a call on. The outer error is for the agent to read, the inner one the app's own.
    pub async fn call(
        &self,
        name: &str,
        arguments: Option<JsonObject>,
    ) -> Result<Result<CallToolResult, ErrorData>, String> {
        // Read each time: the user can change all of this while the agent runs.
        if !Config::load(&self.dir).agents_look {
            return Err(OFF.into());
        }
        let body = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments.unwrap_or_default() },
        })
        .to_string();
        let sent = match self.send(&body).await {
            Err(Failed::NoApp) => {
                self.wake().await?;
                self.send(&body).await
            }
            r => r,
        };
        sent.map_err(|e| match e {
            Failed::NoApp => STARTING.into(),
            Failed::Other(e) => e,
        })
    }

    async fn send(&self, body: &str) -> Result<Result<CallToolResult, ErrorData>, Failed> {
        let access = Access::saved(&self.dir).ok_or(Failed::NoApp)?;
        let r = self
            .http
            .post(access.url())
            .bearer_auth(&access.token)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .header("MCP-Protocol-Version", "2025-06-18")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    Failed::NoApp
                } else if e.is_timeout() {
                    Failed::Other("Asset Atlas took too long to answer.".into())
                } else {
                    Failed::Other(NOT_OPEN.into())
                }
            })?;
        let stranger = || Failed::Other(STRANGER.into());
        if !r.status().is_success() {
            return Err(stranger());
        }
        let text = r.text().await.map_err(|_| stranger())?;
        let mut v: serde_json::Value = serde_json::from_str(&text).map_err(|_| stranger())?;
        let answer = if v["error"].is_object() {
            Err(serde_json::from_value(v["error"].take()).map_err(|_| stranger())?)
        } else {
            Ok(serde_json::from_value(v["result"].take()).map_err(|_| stranger())?)
        };
        *self.seen.lock().unwrap() = Some(Instant::now());
        Ok(answer)
    }

    /// Starts the app and waits until it takes calls.
    async fn wake(&self) -> Result<(), String> {
        let _one = self.starting.lock().await;
        if self.listening().await {
            return Ok(());
        }
        if self
            .seen
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < CLOSED)
        {
            return Err(NOT_OPEN.into());
        }
        (self.start)().map_err(|e| {
            format!("Couldn't start Asset Atlas ({e}). Ask the user to open it, then try again.")
        })?;
        let end = Instant::now() + START_WAIT;
        while Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.listening().await {
                return Ok(());
            }
        }
        Err(STARTING.into())
    }

    async fn listening(&self) -> bool {
        let Some(a) = Access::saved(&self.dir) else {
            return false;
        };
        let connect = tokio::net::TcpStream::connect(("127.0.0.1", a.port));
        matches!(
            tokio::time::timeout(Duration::from_secs(2), connect).await,
            Ok(Ok(_))
        )
    }
}

impl ServerHandler for Bridge {
    fn get_info(&self) -> ServerConfig {
        tools::info()
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools::list()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let answer = tokio::select! {
            // The answer goes nowhere; dropping the request tells the app to stop waiting too.
            _ = context.ct.cancelled() => Err("Cancelled.".to_string()),
            r = self.call(&request.name, request.arguments) => r,
        };
        match answer {
            Ok(r) => r.map(Into::into),
            Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(e)]).into()),
        }
    }
}

/// The command that runs this app, for agents' settings. None when it won't stay valid.
pub fn command() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let var = |n| std::env::var_os(n).map(PathBuf::from);
    settled(&exe, var("APPDIR").as_deref(), var("APPIMAGE"))
}

fn settled(exe: &Path, appdir: Option<&Path>, appimage: Option<PathBuf>) -> Option<PathBuf> {
    // An AppImage runs from a folder that is gone afterwards; the file itself is what to start.
    // The variables can also come from an agent that is an AppImage, so check they're about us.
    if let (Some(dir), Some(file)) = (appdir, appimage)
        && !dir.as_os_str().is_empty()
        && exe.starts_with(dir)
    {
        return Some(file);
    }
    let s = exe.to_string_lossy();
    // macOS runs an app that was never moved out of Downloads from a random folder.
    if s.contains("/AppTranslocation/") {
        return None;
    }
    // Linux adds this when an update replaced the file while it ran.
    Some(
        s.strip_suffix(" (deleted)")
            .map_or_else(|| exe.to_path_buf(), PathBuf::from),
    )
}

/// Opens the app as if the user had, not as a part of the agent that runs us.
fn start_app() -> Result<(), String> {
    let exe = command().ok_or("its place on this computer isn't known")?;
    let mut c = opener(&exe);
    use std::process::Stdio;
    // Our output carries the protocol; the app must not write to it.
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        // Its own group, so it stays open when the agent stops us.
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Through Explorer: agents installed from the Store or as MSIX run in a container that redirects
/// what their child processes save, so the app would keep a second set of settings.
#[cfg(windows)]
fn opener(exe: &Path) -> std::process::Command {
    let win = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut c = std::process::Command::new(Path::new(&win).join("explorer.exe"));
    c.arg(exe);
    c
}

/// Through `open`, so macOS asks for the app's own permissions and not the agent's.
#[cfg(target_os = "macos")]
fn opener(exe: &Path) -> std::process::Command {
    let app = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"));
    match app {
        Some(app) => {
            let mut c = std::process::Command::new("/usr/bin/open");
            c.arg(app);
            c
        }
        None => std::process::Command::new(exe),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn opener(exe: &Path) -> std::process::Command {
    std::process::Command::new(exe)
}

/// Serves one agent over stdin and stdout until it hangs up.
pub fn run() -> i32 {
    let serve = async {
        let bridge = Bridge::new(crate::config::app_data_dir(), Box::new(start_app))?;
        let service = bridge
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| e.to_string())?;
        service.waiting().await.map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    };
    let done = tokio::runtime::Runtime::new()
        .map_err(|e| e.to_string())
        .and_then(|rt| {
            let done = rt.block_on(serve);
            // Reading stdin can't be interrupted; don't wait for it.
            rt.shutdown_background();
            done
        });
    match done {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("asset-atlas {FLAG}: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_one_that_stays() {
        let p = |s: &str| PathBuf::from(s);
        let deb = p("/usr/bin/fab-multi-downloader");
        assert_eq!(settled(&deb, None, None), Some(deb.clone()));
        let deleted = p("/usr/bin/fab-multi-downloader (deleted)");
        assert_eq!(settled(&deleted, None, None), Some(deb.clone()));
        let image = Some(p("/home/u/Asset Atlas.AppImage"));
        let mounted = p("/tmp/.mount_x/usr/bin/fab-multi-downloader");
        let dir = p("/tmp/.mount_x");
        assert_eq!(settled(&mounted, Some(&dir), image.clone()), image);
        // The agent is the AppImage, not us.
        assert_eq!(settled(&deb, Some(&dir), image), Some(deb));
        let moved =
            p("/private/var/folders/x/AppTranslocation/y/d/Asset Atlas.app/Contents/MacOS/a");
        assert_eq!(settled(&moved, None, None), None);
    }
}
