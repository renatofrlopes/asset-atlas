use super::look::{self, Pace};
use super::tools::*;
use super::*;
use crate::auth::SessionStore;
use crate::jobs::JobSnapshot;
use crate::sources::{CatalogItem, Kind, LibraryId, catalog, folder, license_from_slug};
use egs_api::api::types::fab_library::{Category, FabAsset, FabLibrary, ProjectVersion};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

struct NoSession;
impl SessionStore for NoSession {
    fn load(&self) -> Option<String> {
        None
    }
    fn save(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn clear(&self) {}
}

struct TestHost {
    state: AppState,
    dir: tempfile::TempDir,
}
impl Host for TestHost {
    fn app_state(&self) -> &AppState {
        &self.state
    }
}

fn pack(id: &str, title: &str, description: &str, versions: &[&str]) -> FabAsset {
    FabAsset {
        asset_id: id.into(),
        asset_namespace: "ns".into(),
        title: title.into(),
        description: description.into(),
        url: format!("https://www.fab.com/listings/{id}"),
        categories: vec![Category {
            id: "c".into(),
            name: Some("Vehicles".into()),
        }],
        project_versions: versions
            .iter()
            .map(|v| ProjectVersion {
                artifact_id: format!("{id}-{v}"),
                engine_versions: vec![format!("UE_{v}")],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// Junk Cars (5.6 downloaded, 5.7), Bus Stop (5.4), and one brick material, plus an Unreal 5.6
/// project the user added.
fn host() -> TestHost {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let write = |p: &str, text: &str| {
        let p = dir.path().join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write("vault/Junk Cars UE_5.6/Content/Cars/SM_Bus.uasset", "bus");
    write("vault/Junk Cars UE_5.6/Content/Cars/Yard.umap", "yard");
    write("vault/Junk Cars UE_5.6/Content/Cars/read.txt", "hi");
    write("proj/Game.uproject", r#"{"EngineAssociation":"5.6"}"#);
    write("proj/Content/Cars/SM_Bus.uasset", "my own bus");
    write("other/Other.uproject", r#"{"EngineAssociation":"5.6"}"#);
    Config {
        vault_override: Some(dir.path().join("vault")),
        free_library: Some(dir.path().join("free")),
        extra_projects: vec![dir.path().join("proj/Game.uproject")],
        ..Default::default()
    }
    .save(&data)
    .unwrap();
    let lib = FabLibrary {
        results: vec![
            pack(
                "cars",
                "Junk Cars",
                "<p>Rusty &amp; old</p>",
                &["5.6", "5.7"],
            ),
            pack("stop", "Bus Stop", "Where a rusty bus stops", &["5.4"]),
        ],
        ..Default::default()
    };
    crate::config::write_json(&data, "library.json", &lib).unwrap();
    let brick = CatalogItem {
        source: LibraryId::PolyHaven,
        id: "brick_wall".into(),
        title: "Brick Wall".into(),
        kind: Kind::Material,
        categories: vec!["wall".into()],
        tags: vec!["rusty".into()],
        thumbnail: None,
        page_url: "https://polyhaven.com/a/brick_wall".into(),
        author: Some("Someone".into()),
        license: license_from_slug("cc0"),
        sizes: vec!["1K".into(), "2K".into()],
    };
    let size = dir.path().join("free/PolyHaven/brick_wall/2K");
    std::fs::create_dir_all(&size).unwrap();
    std::fs::write(size.join("diff.png"), "x").unwrap();
    folder::finish(&size, &brick, "2K", &["diff.png".into()]).unwrap();
    let cat = catalog::CachedCatalog {
        fetched_at: catalog::now_secs(),
        items: vec![brick],
    };
    catalog::save(&data, LibraryId::PolyHaven, &cat).unwrap();
    TestHost {
        state: AppState::with(data, Box::new(NoSession)),
        dir,
    }
}

use crate::config::Config;

fn ids(r: &look::SearchResult) -> Vec<&str> {
    r.assets.iter().map(|a| a.id.as_str()).collect()
}

#[test]
fn search_joins_sources_and_filters() {
    let h = host();
    let s = &h.state;
    let q = |a: SearchArgs| look::search(s, &a);
    let rusty = q(SearchArgs {
        query: Some("rusty".into()),
        ..Default::default()
    });
    assert_eq!(ids(&rusty), ["stop", "cars", "brick_wall"]);
    assert!(rusty.assets[0].description_only && !rusty.assets[2].description_only);
    assert_eq!(rusty.assets[1].downloaded, ["5.6"]);
    assert_eq!(rusty.assets[1].engine_versions, ["5.7", "5.6"]);
    assert_eq!(rusty.assets[2].downloaded, ["2K"]);
    assert_eq!(rusty.not_loaded, [Source::Ambientcg]);

    let only = |a: SearchArgs| ids(&q(a)).join(",");
    assert_eq!(
        only(SearchArgs {
            engine_version: Some("UE_5.7".into()),
            ..Default::default()
        }),
        "cars,brick_wall"
    );
    assert_eq!(
        only(SearchArgs {
            downloaded: Some(false),
            ..Default::default()
        }),
        "stop"
    );
    assert_eq!(
        only(SearchArgs {
            kind: Some(KindArg::Material),
            ..Default::default()
        }),
        "brick_wall"
    );
    assert_eq!(
        only(SearchArgs {
            query: Some("rusty".into()),
            sources: Some(vec![Source::Polyhaven]),
            ..Default::default()
        }),
        "brick_wall"
    );
}

#[test]
fn search_pages() {
    let h = host();
    let at = |offset| {
        look::search(
            &h.state,
            &SearchArgs {
                limit: Some(2),
                offset,
                ..Default::default()
            },
        )
    };
    let first = at(None);
    assert_eq!((ids(&first).len(), first.total), (2, 3));
    assert_eq!(first.next_offset, Some(2));
    let last = at(Some(2));
    assert_eq!((ids(&last), last.next_offset), (vec!["brick_wall"], None));
    assert!(ids(&at(Some(u32::MAX))).is_empty());
}

#[test]
fn asset_details_are_plain_text_with_known_sizes() {
    let h = host();
    crate::config::write_json(
        &h.state.data_dir,
        "sizes.json",
        &json!({"cars-5.7": {"install": 20, "download": 10}}),
    )
    .unwrap();
    let get = |source, id: &str| {
        look::asset(
            &h.state,
            &AssetRef {
                source,
                id: id.into(),
                engine_version: None,
            },
        )
    };
    let v = serde_json::to_value(get(Source::Fab, "cars").unwrap()).unwrap();
    assert_eq!(v["description"], "Rusty & old");
    assert_eq!(v["builds"][0].get("downloadBytes"), None);
    assert_eq!(v["builds"][1]["downloadBytes"], 10);
    let v = serde_json::to_value(get(Source::Polyhaven, "brick_wall").unwrap()).unwrap();
    assert_eq!(v["licenseDetails"]["label"], "CC0 1.0");
    assert!(get(Source::Fab, "nope").is_err());
    assert!(
        get(Source::Ambientcg, "x")
            .unwrap_err()
            .contains("isn't loaded")
    );
}

#[tokio::test]
async fn files_of_a_downloaded_pack_come_from_disk() {
    let h = host();
    let r = look::files(
        &h.state,
        &FilesArgs {
            id: "cars".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((r.engine_version.as_str(), r.total), ("5.6", 3));
    let paths: Vec<_> = r.files.iter().map(|f| f.game_path.as_deref()).collect();
    assert_eq!(
        paths,
        [Some("/Game/Cars/SM_Bus"), Some("/Game/Cars/Yard"), None]
    );
    let few = look::files(
        &h.state,
        &FilesArgs {
            id: "cars".into(),
            contains: Some("sm_".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((few.total, few.total_bytes), (1, 3));
    let wrong = look::files(
        &h.state,
        &FilesArgs {
            id: "cars".into(),
            engine_version: Some("4.0".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(wrong.contains("5.7, 5.6"), "{wrong}");
}

#[tokio::test]
async fn files_need_a_sign_in_when_not_downloaded() {
    let h = host();
    let e = look::files(
        &h.state,
        &FilesArgs {
            id: "stop".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(e.contains("Not signed in"), "{e}");
}

/// A project's path as the app lists it: temp folders are often behind a link (macOS) or a
/// short name (Windows).
fn shown_path(h: &TestHost, sub: &str) -> String {
    let p = crate::projects::project_at_any(&h.dir.path().join(sub), None);
    p.unwrap().path
}

fn asset_ref(source: Source, id: &str, version: Option<&str>) -> AssetRef {
    AssetRef {
        source,
        id: id.into(),
        engine_version: version.map(Into::into),
    }
}

#[tokio::test]
async fn preview_reports_each_asset() {
    let h = host();
    let path = &shown_path(&h, "proj/Game.uproject");
    let project = look::listed_project(&h.state, path).unwrap();
    let args = PreviewArgs {
        project_path: path.into(),
        assets: vec![
            asset_ref(Source::Fab, "cars", None),
            asset_ref(Source::Fab, "cars", Some("5.7")),
            asset_ref(Source::Fab, "stop", None),
            asset_ref(Source::Polyhaven, "brick_wall", None),
            asset_ref(Source::Fab, "nope", None),
        ],
    };
    let r = look::preview(&h.state, project, &args).await.unwrap();
    let a = &r.assets;
    // SM_Bus differs in the project, and would be kept.
    assert_eq!((a[0].needs_download, a[0].differing_files_kept), (false, 1));
    assert_eq!(a[0].engine_version.as_deref(), Some("5.6"));
    assert!(a[1].warnings.iter().any(|w| w.contains("instead of 5.7")));
    // Not signed in: the size stays unknown, and the result says so.
    assert!(a[2].needs_download && a[2].download_bytes.is_none() && r.size_incomplete);
    assert_eq!(
        (a[3].size.as_deref(), a[3].needs_download),
        (Some("2K"), false)
    );
    assert!(a[4].error.is_some());
    // Looking left the project alone.
    let bus = h.dir.path().join("proj/Content/Cars/SM_Bus.uasset");
    assert_eq!(std::fs::read_to_string(bus).unwrap(), "my own bus");
}

#[test]
fn only_listed_projects_are_accepted() {
    let h = host();
    // A real project, but not one in the app's list.
    let other = shown_path(&h, "other/Other.uproject");
    assert!(crate::add::project_for(&other).is_ok());
    let e = look::listed_project(&h.state, &other).unwrap_err();
    assert!(e.contains("list_projects"), "{e}");
}

#[test]
fn default_build_prefers_the_project_version_then_older() {
    let h = host();
    let cars = look::fab_item(&h.state, "cars").unwrap();
    let pick = |v| look::default_build(&cars, v).unwrap();
    assert_eq!(pick(Some("5.6")), "5.6");
    assert_eq!(pick(Some("5.10")), "5.7");
    assert_eq!(pick(Some("5.3")), "5.6");
    assert_eq!(pick(None), "5.7");
}

#[test]
fn game_paths() {
    assert_eq!(look::game_path("Content/A/B.uasset").unwrap(), "/Game/A/B");
    assert_eq!(look::game_path("Content/A/B.uexp"), None);
    assert_eq!(look::game_path("Config/B.uasset"), None);
}

#[test]
fn manifest_reads_are_paced() {
    let mut p = Pace::default();
    let t = Instant::now();
    for _ in 0..10 {
        p.take(t).unwrap();
    }
    assert_eq!(p.take(t + Duration::from_secs(20)), Err(41));
    assert!(p.take(t + Duration::from_secs(60)).is_ok());
    p.pause(t + Duration::from_secs(61));
    assert!(p.take(t + Duration::from_secs(100)).is_err());
    assert!(p.take(t + Duration::from_secs(122)).is_ok());
}

#[test]
fn large_pictures_are_shrunk_and_junk_is_dropped() {
    let mut px = 7u32;
    let noisy = image::RgbImage::from_fn(900, 600, |_, _| {
        px = px.wrapping_mul(1_103_515_245).wrapping_add(12345);
        image::Rgb([(px >> 16) as u8, (px >> 8) as u8, px as u8])
    });
    let mut png = std::io::Cursor::new(vec![]);
    noisy.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let (small, mime) = look::fit_image(png.into_inner()).unwrap();
    assert_eq!(mime, "image/jpeg");
    assert_eq!(image::load_from_memory(&small).unwrap().width(), 512);
    assert!(look::fit_image(b"<html>".to_vec()).is_none());
}

fn job(key: &str, state: &str) -> JobSnapshot {
    JobSnapshot {
        key: key.into(),
        state: state.into(),
        ..Default::default()
    }
}

#[tokio::test(start_paused = true)]
async fn waiting_for_jobs_ends_when_one_does() {
    let b = crate::jobs::JobBoard::default();
    b.record(job("a", "downloading"));
    b.record(job("b", "done"));
    let start = tokio::time::Instant::now();
    let r = look::jobs(&b, &["b".into(), "x".into()], Duration::from_secs(30)).await;
    assert_eq!((r.jobs.len(), r.unknown), (1, vec!["x".to_string()]));
    assert_eq!(start.elapsed(), Duration::ZERO, "nothing to wait for");
    let end = async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        b.record(job("a", "failed"));
    };
    let (r, _) = tokio::join!(look::jobs(&b, &[], Duration::from_secs(30)), end);
    assert!(r.jobs.iter().any(|j| j.key == "a" && j.state == "failed"));
    assert!(start.elapsed() < Duration::from_secs(6));
    b.record(job("a", "queued"));
    look::jobs(&b, &[], Duration::from_secs(30)).await;
    assert!(
        start.elapsed() >= Duration::from_secs(35),
        "gives up in time"
    );
}

// ───────────── over HTTP ─────────────

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn post(url: &str, token: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(url)
        .bearer_auth(token)
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .body(body.to_string())
}

async fn call(v: &AgentsView, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let (url, token) = (v.url.as_ref().unwrap(), v.token.as_ref().unwrap());
    let r = post(url, token, body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    serde_json::from_str(&r.text().await.unwrap()).unwrap()
}

async fn switched_on() -> (Arc<TestHost>, AgentsView) {
    let h = Arc::new(host());
    h.state.config.lock().unwrap().agents_look = true;
    // Its own port: tests run side by side.
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let access = Access {
        port: free.local_addr().unwrap().port(),
        token: new_token().unwrap(),
    };
    access.save(&h.state.data_dir).unwrap();
    drop(free);
    let v = Agents::restart(h.clone(), true).await;
    assert_eq!(v.error, None);
    (h, v)
}

#[tokio::test]
async fn an_agent_can_look_around() {
    let (_h, v) = switched_on().await;
    let init = call(
        &v,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {},
               "clientInfo": {"name": "t", "version": "1"}}),
    )
    .await;
    assert_eq!(init["result"]["serverInfo"]["name"], "asset-atlas");
    let tools = call(&v, "tools/list", json!({})).await;
    let mut names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            assert_eq!(t["annotations"]["readOnlyHint"], true);
            t["name"].as_str().unwrap()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "get_asset",
            "get_jobs",
            "get_status",
            "list_asset_files",
            "list_projects",
            "preview_add",
            "search_assets"
        ]
    );
    let tool = async |name: &str, args: Value| {
        let r = call(&v, "tools/call", json!({"name": name, "arguments": args})).await;
        r["result"].clone()
    };
    let r = tool("search_assets", json!({"query": "junk"})).await;
    assert_eq!(r["structuredContent"]["assets"][0]["id"], "cars");
    let r = tool("get_status", json!({})).await;
    assert_eq!(r["structuredContent"]["signedIn"], false);
    assert_eq!(r["structuredContent"]["changesAllowed"], false);
    let r = tool("list_projects", json!({})).await;
    let listed = r["structuredContent"]["projects"].as_array().unwrap();
    assert!(listed.iter().any(|p| p["engineVersion"] == "5.6"));
    let r = tool("get_asset", json!({"source": "fab", "id": "nope"})).await;
    assert_eq!(r["isError"], true);
}

#[tokio::test]
async fn strangers_are_refused() {
    let (_h, v) = switched_on().await;
    let (url, token) = (v.url.unwrap(), v.token.unwrap());
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}});
    let status = async |r: reqwest::RequestBuilder| r.send().await.unwrap().status().as_u16();
    assert_eq!(status(post(&url, &token, list.clone())).await, 200);
    assert_eq!(status(post(&url, "aa_wrong", list.clone())).await, 401);
    assert_eq!(
        status(client().post(&url).body(list.to_string())).await,
        401
    );
    let web = post(&url, &token, list.clone()).header("Origin", "https://evil.example");
    assert_eq!(status(web).await, 403);
    let rebound = post(&url, &token, list).header("Host", "evil.example");
    assert_eq!(status(rebound).await, 403);
}

#[tokio::test]
async fn switching_off_shuts_the_server_and_on_keeps_the_address() {
    let (h, v) = switched_on().await;
    let url = v.url.clone().unwrap();
    h.state.config.lock().unwrap().agents_look = false;
    let off = Agents::restart(h.clone(), true).await;
    assert_eq!((off.url, off.token), (None, None));
    assert!(client().post(&url).send().await.is_err());
    h.state.config.lock().unwrap().agents_look = true;
    let on = Agents::restart(h.clone(), true).await;
    assert_eq!((on.url, on.token), (v.url, v.token));
}

#[tokio::test]
async fn a_taken_port_is_reported_or_replaced() {
    let (h, v) = switched_on().await;
    h.state.config.lock().unwrap().agents_look = false;
    Agents::restart(h.clone(), true).await;
    let port = Access::load(&h.state.data_dir).unwrap().port;
    let _other = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    h.state.config.lock().unwrap().agents_look = true;
    let stuck = Agents::restart(h.clone(), false).await;
    assert!(stuck.enabled && stuck.url.is_none());
    assert!(stuck.error.unwrap().contains("in use"));
    let moved = Agents::restart(h.clone(), true).await;
    assert!(moved.error.is_none() && moved.url.is_some() && moved.url != v.url);
}

#[cfg(unix)]
#[test]
fn the_token_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let a = Access::load(d.path()).unwrap();
    a.save(d.path()).unwrap();
    a.save(d.path()).unwrap();
    let mode = std::fs::metadata(d.path().join(ACCESS_FILE))
        .unwrap()
        .permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    assert_eq!(Access::load(d.path()).unwrap(), a);
}
