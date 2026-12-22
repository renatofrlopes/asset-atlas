//! Tauri commands for the free-library tabs, and the download job that runs on the shared queue.
use super::folder::{self, AssetState};
use super::{
    CatalogItem, DownloadPlan, LibraryId, SIZES, ambientcg, catalog, fetchfile, polyhaven,
};
use crate::download::{Advance, JobInfo, Tracker, emit, enqueue_job};
use crate::error::AppError;
use crate::state::AppState;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

fn api_http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(catalog::http_client)
}

/// For asset files: no overall time limit (8K files are large), but a stalled read fails.
fn file_http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(super::user_agent())
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .unwrap_or_default()
    })
}

pub(crate) fn parse_lib(lib: &str) -> Result<LibraryId, String> {
    LibraryId::parse(lib).ok_or_else(|| format!("Unknown library: {lib}"))
}

pub fn queue_key(lib: LibraryId, id: &str, resolved: &str) -> String {
    format!("{}:{id}:{resolved}", lib.key())
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Queue,
    AlreadyComplete,
    NoFolder,
}

pub fn decide(resolved: &str, state: Option<&AssetState>, folder: Option<&Path>) -> Decision {
    if folder.is_none() {
        Decision::NoFolder
    } else if state.is_some_and(|s| s.complete.iter().any(|c| c == resolved)) {
        Decision::AlreadyComplete
    } else {
        Decision::Queue
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    pub items: Vec<CatalogItem>,
    pub fetched_at: u64,
    pub note: Option<String>,
    /// Older than a day: the UI refreshes it in the background.
    pub stale: bool,
}

/// The saved catalog, shown at once even when it's old (`stale` asks the UI to refresh it in the
/// background); `None` when there is none or a refresh was asked for.
pub fn serve_cached(
    cached: Option<&catalog::CachedCatalog>,
    refresh: bool,
    now: u64,
) -> Option<CatalogView> {
    let c = cached.filter(|_| !refresh)?;
    Some(CatalogView {
        items: c.items.clone(),
        fetched_at: c.fetched_at,
        note: None,
        stale: catalog::is_stale(c, now),
    })
}

/// A size to download: one of `SIZES`, or a size label an earlier plan resolved to (a Retry sends
/// that back, e.g. "COMPILED" for an ambientCG asset without sizes). It becomes a folder name.
pub fn check_size(size: &str) -> Result<(), String> {
    if !size.is_empty()
        && size.len() <= 32
        && size.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        Ok(())
    } else {
        Err(format!("Unknown size: {size}"))
    }
}

#[tauri::command]
pub async fn get_catalog(
    app: AppHandle,
    lib: String,
    refresh: bool,
) -> Result<CatalogView, String> {
    load_catalog(&app.state::<AppState>().data_dir, parse_lib(&lib)?, refresh).await
}

/// The saved catalog, or a freshly fetched one when there is none or `refresh` is set.
pub async fn load_catalog(
    data_dir: &Path,
    lib: LibraryId,
    refresh: bool,
) -> Result<CatalogView, String> {
    let now = catalog::now_secs();
    if let Some(v) = serve_cached(catalog::load(data_dir, lib).as_ref(), refresh, now) {
        return Ok(v);
    }
    let fetched = catalog::fetch(api_http(), lib).await;
    match catalog::refresh(data_dir, lib, fetched, now) {
        (Some(c), note) => Ok(CatalogView {
            items: c.items,
            fetched_at: c.fetched_at,
            note,
            stale: false,
        }),
        (None, note) => Err(note.unwrap_or_else(|| "Couldn't load the catalog".into())),
    }
}

pub(crate) fn free_root(state: &AppState) -> Option<PathBuf> {
    state.config.lock().unwrap().free_library.clone()
}

#[tauri::command(async)]
pub fn get_free_states(
    state: State<'_, AppState>,
    lib: String,
) -> Result<HashMap<String, AssetState>, String> {
    let lib = parse_lib(&lib)?;
    Ok(free_root(&state)
        .map(|r| folder::scan(&r, lib))
        .unwrap_or_default())
}

#[tauri::command]
pub fn get_free_library(state: State<'_, AppState>) -> Option<String> {
    free_root(&state).map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn set_free_library(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.free_library = Some(PathBuf::from(path));
    cfg.save(&state.data_dir).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_free_size(state: State<'_, AppState>) -> String {
    state.config.lock().unwrap().free_size.clone()
}

#[tauri::command]
pub fn set_free_size(state: State<'_, AppState>, size: String) -> Result<(), String> {
    if !SIZES.contains(&size.as_str()) {
        return Err(format!("Unknown size: {size}"));
    }
    let mut cfg = state.config.lock().unwrap();
    cfg.free_size = size;
    cfg.save(&state.data_dir).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_last_tab(state: State<'_, AppState>) -> String {
    state.config.lock().unwrap().last_tab.clone()
}

#[tauri::command]
pub fn set_last_tab(state: State<'_, AppState>, tab: String) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.last_tab = tab;
    cfg.save(&state.data_dir).map_err(|e| e.to_string())
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum FreeStart {
    Queued,
    AlreadyComplete,
    AlreadyQueued,
    NoFolder,
}

/// What to download for `item` at the picked size, asked from the library's API.
pub(crate) async fn plan_for(
    lib: LibraryId,
    item: &CatalogItem,
    size: &str,
) -> Result<DownloadPlan, AppError> {
    let plan = match lib {
        LibraryId::PolyHaven => {
            let files =
                catalog::get_json(api_http(), &format!("{}/files/{}", polyhaven::API, item.id))
                    .await?;
            polyhaven::plan_files(item.kind, &files, size)
        }
        LibraryId::AmbientCg => {
            let url = format!("{}?id={}&include=downloads", ambientcg::API, item.id);
            let json = catalog::get_json(api_http(), &url).await?;
            ambientcg::plan_download(item.kind, &json["assets"][0], size)
        }
    };
    plan.ok_or_else(|| AppError::Other(format!("{} has nothing to download at {size}", item.title)))
}

#[tauri::command]
pub async fn start_free_download(
    app: AppHandle,
    lib: String,
    id: String,
    size: String,
) -> Result<FreeStart, String> {
    let lib = parse_lib(&lib)?;
    check_size(&size)?;
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    {
        return Err(format!("Unexpected asset id: {id}"));
    }
    let (root, data_dir) = {
        let state = app.state::<AppState>();
        (free_root(&state), state.data_dir.clone())
    };
    let Some(root) = root else {
        return Ok(FreeStart::NoFolder);
    };
    let item = catalog::load(&data_dir, lib)
        .and_then(|c| c.items.into_iter().find(|i| i.id == id))
        .ok_or_else(|| format!("{id} isn't in the {} list; refresh it", lib.folder()))?;
    let plan = plan_for(lib, &item, &size)
        .await
        .map_err(|e| e.to_string())?;
    let states = folder::scan(&root, lib);
    match decide(&plan.resolved_size, states.get(&id), Some(&root)) {
        Decision::NoFolder => return Ok(FreeStart::NoFolder),
        Decision::AlreadyComplete => return Ok(FreeStart::AlreadyComplete),
        Decision::Queue => {}
    }
    if queue_free(&app, lib, item, plan, root) {
        Ok(FreeStart::Queued)
    } else {
        Ok(FreeStart::AlreadyQueued)
    }
}

/// Queues a planned download. False when the same one is already queued.
pub fn queue_free(
    app: &AppHandle,
    lib: LibraryId,
    item: CatalogItem,
    plan: DownloadPlan,
    root: PathBuf,
) -> bool {
    let key = queue_key(lib, &item.id, &plan.resolved_size);
    let info = JobInfo::free(&key, &item.title, &plan.resolved_size);
    let (h, i) = (app.clone(), info.clone());
    enqueue_job(app, &info, move |tok| {
        run_free(h, lib, item, plan, root, i, tok)
    })
}

async fn run_free(
    app: AppHandle,
    lib: LibraryId,
    item: CatalogItem,
    plan: DownloadPlan,
    root: PathBuf,
    info: JobInfo,
    tok: CancellationToken,
) {
    match download_free(&app, lib, &item, &plan, &root, &info, &info.key, &tok).await {
        Ok(()) => emit(&app, &info, "done", 0, 0, 0, None),
        Err(AppError::Cancelled) => emit(&app, &info, "cancelled", 0, 0, 0, None),
        Err(e) => emit(&app, &info, "failed", 0, 0, 0, Some(e.to_string())),
    }
}

/// Downloads `plan` into the library. `lock` names the asset-size lock (the plain download's
/// queue key), so this and a plain download of the same size never write at once.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn download_free(
    app: &AppHandle,
    lib: LibraryId,
    item: &CatalogItem,
    plan: &DownloadPlan,
    root: &Path,
    info: &JobInfo,
    lock: &str,
    tok: &CancellationToken,
) -> Result<(), AppError> {
    if tok.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let state = app.state::<AppState>();
    let _guard = tokio::select! {
        _ = tok.cancelled() => return Err(AppError::Cancelled),
        g = state.asset_locks.lock(lock) => g,
    };
    let dir = folder::size_dir(root, lib, &item.id, &plan.resolved_size)?;
    // Another job may have finished this size while this one waited for the lock.
    if folder::is_complete(&dir) {
        return Ok(());
    }
    tokio::fs::create_dir_all(&dir).await?;
    tokio::fs::write(dir.join(folder::INCOMPLETE), b"").await?;
    let total: u64 = plan.files.iter().filter_map(|f| f.size).sum();
    let tracker = Tracker::new(total);
    let on = |a: Advance| tracker.add(app, info, "downloading", a);
    emit(app, info, "downloading", 0, total, 0, None);
    let mut files = vec![];
    for f in &plan.files {
        let dest = crate::download::safe_join(&dir, &f.rel_path)?;
        let have = tokio::fs::metadata(&dest).await.ok().map(|m| m.len());
        // A file finished by an earlier, interrupted run is kept (md5 files were checked then).
        if have.is_some() && have == f.size {
            on(Advance::Skipped(have.unwrap_or(0)));
        } else {
            fetchfile::fetch_file(file_http(), f, &dir, tok, &on).await?;
        }
        if f.unzip {
            let (z, d) = (dest.clone(), dir.clone());
            let mut extracted = tokio::task::spawn_blocking(move || fetchfile::extract_zip(&z, &d))
                .await
                .map_err(|e| AppError::Other(e.to_string()))??;
            files.append(&mut extracted);
        } else {
            files.push(f.rel_path.clone());
        }
    }
    folder::finish(&dir, item, &plan.resolved_size, &files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::folder::AssetState;
    use std::path::Path;

    #[test]
    fn queue_key_uses_resolved_size() {
        assert_eq!(
            queue_key(LibraryId::PolyHaven, "rock", "4K"),
            "polyhaven:rock:4K"
        );
    }

    #[test]
    fn start_decision_already_complete_when_resolved_size_on_disk() {
        let folder = Some(Path::new("D:/Free"));
        let st = AssetState {
            complete: vec!["4K".into()],
            incomplete: vec![],
        };
        assert_eq!(decide("4K", Some(&st), folder), Decision::AlreadyComplete);
        let st = AssetState {
            complete: vec!["2K".into()],
            incomplete: vec!["4K".into()],
        };
        assert_eq!(decide("4K", Some(&st), folder), Decision::Queue);
        assert_eq!(decide("4K", None, folder), Decision::Queue);
    }

    #[test]
    fn cached_catalog_served_without_fetch_even_when_stale() {
        use crate::sources::catalog::CachedCatalog;
        let c = CachedCatalog {
            fetched_at: 1_000,
            items: vec![],
        };
        let v = serve_cached(Some(&c), false, 1_000 + 2 * 86_400).unwrap();
        assert!(v.stale);
        assert_eq!(v.fetched_at, 1_000);
        assert!(!serve_cached(Some(&c), false, 1_001).unwrap().stale);
        assert!(serve_cached(Some(&c), true, 1_001).is_none());
        assert!(serve_cached(None, false, 1_001).is_none());
    }

    #[test]
    fn start_size_accepts_resolved_labels_for_retry() {
        for ok in ["1K", "8K", "COMPILED", "SBSAR", "LQ-2K-PNG"] {
            assert!(check_size(ok).is_ok(), "{ok}");
        }
        for bad in ["", "../x", "a/b", "2K:x"] {
            assert!(check_size(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn start_decision_no_folder() {
        let st = AssetState {
            complete: vec!["4K".into()],
            incomplete: vec![],
        };
        assert_eq!(decide("4K", Some(&st), None), Decision::NoFolder);
    }

    /// Hits the real APIs; run by hand with `cargo test --lib live_plans -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_plans() {
        use crate::sources::{Kind, license_from_slug};
        let mk = |source, id: &str, kind| CatalogItem {
            source,
            id: id.into(),
            title: id.into(),
            kind,
            categories: vec![],
            tags: vec![],
            thumbnail: None,
            page_url: String::new(),
            author: None,
            license: license_from_slug("cc0"),
            sizes: vec![],
        };
        for (lib, id, kind) in [
            (LibraryId::PolyHaven, "rock_wall_08", Kind::Material),
            (LibraryId::PolyHaven, "ArmChair_01", Kind::Model),
            (LibraryId::PolyHaven, "abandoned_parking", Kind::Hdri),
            (LibraryId::AmbientCg, "Bricks076C", Kind::Material),
        ] {
            let plan = plan_for(lib, &mk(lib, id, kind), "2K").await.unwrap();
            let mb = plan.files.iter().filter_map(|f| f.size).sum::<u64>() / 1_000_000;
            println!(
                "{id}: {} files, {mb} MB at {}",
                plan.files.len(),
                plan.resolved_size
            );
            assert_eq!(plan.resolved_size, "2K");
        }
    }
}
