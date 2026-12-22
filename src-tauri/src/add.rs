//! "Add to project": copy cached assets into an Unreal project, downloading first if needed.
use crate::library::{LibraryItem, version_key};

/// Picks the cached version to copy: (version, needs_download).
/// Selected if downloaded; else the downloaded version closest to the project's (ties prefer the
/// older one); else the selected version, which must be downloaded first.
pub fn choose_version(item: &LibraryItem, selected: &str, project: Option<&str>) -> (String, bool) {
    if item.downloaded.iter().any(|v| v == selected) {
        return (selected.to_string(), false);
    }
    let num = |v: &str| {
        let (a, b) = version_key(v);
        a as i64 * 1000 + b as i64
    };
    let best = match project {
        Some(p) => item
            .downloaded
            .iter()
            .min_by_key(|v| ((num(v) - num(p)).abs(), num(v))),
        None => item.downloaded.iter().max_by_key(|v| num(v)),
    };
    match best {
        Some(v) => (v.clone(), false),
        None => (selected.to_string(), true),
    }
}

/// True when the cached folder can't be copied as-is: missing, or left incomplete
/// (then it must be fetched/resumed from Epic first). Complete folders need no network.
pub fn needs_fetch(folder: &std::path::Path) -> bool {
    !folder.join("Content").is_dir() || folder.join(crate::vault::INCOMPLETE_MARKER).exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::AssetVersion;

    fn item(downloaded: &[&str], incomplete: &[&str]) -> LibraryItem {
        LibraryItem {
            asset_id: "a".into(),
            namespace: "n".into(),
            title: "t".into(),
            thumbnail: None,
            categories: vec![],
            versions: vec![AssetVersion {
                artifact_id: "A".into(),
                engine_versions: vec!["5.6".into(), "5.7".into(), "5.8".into()],
            }],
            downloaded: downloaded.iter().map(|s| s.to_string()).collect(),
            incomplete: incomplete.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn pick_project_exact_path_wins_on_case_sensitive_systems() {
        use crate::platform::Os;
        let p = |path: &str, name: &str| UeProject {
            name: name.into(),
            engine: crate::projects::Engine::Unreal,
            path: path.into(),
            dir: String::new(),
            engine_version: None,
            last_opened: None,
        };
        // newest first: "Game" before "game"
        let list = || {
            vec![
                p("/p/Game/Game.uproject", "Game"),
                p("/p/game/game.uproject", "game"),
            ]
        };
        assert_eq!(
            pick_project(list(), "/p/game/game.uproject", Os::Linux)
                .unwrap()
                .name,
            "game"
        );
        assert_eq!(
            pick_project(list(), "/p/game/GAME.uproject", Os::Linux),
            None
        );
        assert_eq!(
            pick_project(list(), "/P/GAME/GAME.UPROJECT", Os::Windows)
                .unwrap()
                .name,
            "Game"
        );
    }

    fn project() -> UeProject {
        UeProject {
            name: "Game".into(),
            engine: crate::projects::Engine::Unreal,
            path: "P:/Game/Game.uproject".into(),
            dir: "P:/Game".into(),
            engine_version: Some("5.8".into()),
            last_opened: None,
        }
    }

    #[test]
    fn prepare_copies_is_all_or_nothing() {
        let items: HashMap<String, LibraryItem> = [("a".to_string(), item(&["5.7"], &[]))].into();
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let pref = HashMap::new();
        let ok = prepare_copies(&items, &ids(&["a"]), &pref, &project()).unwrap();
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].1.key, "copy:a:P:/Game/Game.uproject");
        assert_eq!(ok[0].0.engine_version, "5.7");
        assert!(prepare_copies(&items, &ids(&["a", "zzz"]), &pref, &project()).is_err());
    }

    #[test]
    fn complete_cached_folder_needs_no_fetch() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("T UE_5.7");
        assert!(needs_fetch(&f), "missing folder");
        std::fs::create_dir_all(f.join("Content")).unwrap();
        assert!(!needs_fetch(&f), "complete folder");
        std::fs::write(f.join(crate::vault::INCOMPLETE_MARKER), "").unwrap();
        assert!(needs_fetch(&f), "incomplete folder");
    }

    #[test]
    fn choose_version_rules() {
        assert_eq!(
            choose_version(&item(&["5.7"], &[]), "5.7", Some("5.8")),
            ("5.7".into(), false)
        );
        assert_eq!(
            choose_version(&item(&["5.6", "5.8"], &[]), "5.7", Some("5.7")),
            ("5.6".into(), false)
        );
        assert_eq!(
            choose_version(&item(&["5.6", "5.8"], &[]), "5.7", Some("5.8")),
            ("5.8".into(), false)
        );
        assert_eq!(
            choose_version(&item(&["5.6"], &[]), "5.8", None),
            ("5.6".into(), false)
        );
        assert_eq!(
            choose_version(&item(&[], &[]), "5.8", Some("5.8")),
            ("5.8".into(), true)
        );
        assert_eq!(
            choose_version(&item(&[], &["5.8"]), "5.8", Some("5.8")),
            ("5.8".into(), true)
        );
    }

    #[test]
    fn fab_add_refuses_other_engines() {
        let mut p = project();
        assert!(require_unreal(p.clone()).is_ok());
        p.engine = crate::projects::Engine::Unity;
        assert_eq!(
            require_unreal(p).unwrap_err(),
            "Fab assets can only be added to Unreal projects."
        );
    }
}

// ───────────────────────── Tauri commands ─────────────────────────

use crate::copy::{
    ConflictPolicy, VersionCheck, check_versions, copy_files, plan_copy, version_warning,
};
use crate::download::{DownloadJob, JobInfo, Tracker, emit, enqueue_job, ensure_downloaded};
use crate::error::AppError;
use crate::projects::UeProject;
use crate::state::AppState;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCheck {
    pub asset_id: String,
    pub title: String,
    pub use_version: String,
    pub needs_download: bool,
    pub version_check: VersionCheck,
    pub message: Option<String>,
    /// Differing files already in the project (0 when the asset must be downloaded first).
    pub conflicts: usize,
}

/// The listed project the UI picked: exact path first; ignoring case only on Windows.
pub fn pick_project(
    list: Vec<UeProject>,
    path: &str,
    os: crate::platform::Os,
) -> Option<UeProject> {
    let exact = list
        .iter()
        .position(|p| Path::new(&p.path) == Path::new(path));
    let i = exact.or_else(|| {
        (os == crate::platform::Os::Windows)
            .then(|| list.iter().position(|p| p.path.eq_ignore_ascii_case(path)))
            .flatten()
    })?;
    list.into_iter().nth(i)
}

/// The project (of any engine) the UI picked by path.
pub fn project_for(path: &str) -> Result<UeProject, String> {
    let roots = crate::platform::EpicRoots::current().ok_or("No home folder.")?;
    let lists = crate::platform::EngineLists::current();
    let list = crate::projects::discover(&roots, &lists, &[PathBuf::from(path)]);
    pick_project(list, path, roots.os).ok_or_else(|| format!("Project not found: {path}"))
}

/// Fab assets are Unreal content: other engines' projects are refused.
pub fn require_unreal(p: UeProject) -> Result<UeProject, String> {
    if p.engine == crate::projects::Engine::Unreal {
        Ok(p)
    } else {
        Err("Fab assets can only be added to Unreal projects.".into())
    }
}

fn items_by_id(state: &AppState) -> Result<HashMap<String, LibraryItem>, String> {
    let lib = crate::library::load_cached_library(state).ok_or("Library not loaded yet.")?;
    Ok(crate::library::build_items(state, &lib)
        .into_iter()
        .map(|i| (i.asset_id.clone(), i))
        .collect())
}

pub fn job_for(item: &LibraryItem, version: &str) -> Result<DownloadJob, String> {
    let artifact = crate::verify::pick_version_for_folder(item, version)
        .ok_or_else(|| format!("{} has no build for UE {version}.", item.title))?;
    Ok(DownloadJob {
        asset_id: item.asset_id.clone(),
        namespace: item.namespace.clone(),
        title: item.title.clone(),
        artifact_id: artifact,
        engine_version: version.to_string(),
        only_files: None,
    })
}

/// The job that copies one version of an asset into a project.
pub fn copy_job(
    item: &LibraryItem,
    ver: String,
    project: &UeProject,
) -> Result<(DownloadJob, JobInfo), String> {
    let job = job_for(item, &ver)?;
    let info = JobInfo {
        key: format!("copy:{}:{}", item.asset_id, project.path),
        kind: "copy",
        target: Some(project.name.clone()),
        asset_id: item.asset_id.clone(),
        title: item.title.clone(),
        engine_version: ver,
    };
    Ok((job, info))
}

/// Resolves every requested asset to a copy job before anything is queued, so one bad
/// id fails the whole request instead of leaving it half-started.
pub fn prepare_copies(
    items: &HashMap<String, LibraryItem>,
    asset_ids: &[String],
    preferred: &HashMap<String, String>,
    project: &UeProject,
) -> Result<Vec<(DownloadJob, JobInfo)>, String> {
    asset_ids
        .iter()
        .map(|id| {
            let item = items.get(id).ok_or_else(|| format!("Unknown asset {id}"))?;
            let selected = preferred.get(id).cloned().unwrap_or_default();
            let (ver, _) = choose_version(item, &selected, project.engine_version.as_deref());
            copy_job(item, ver, project)
        })
        .collect()
}

#[tauri::command]
pub async fn check_add_to_project(
    app: AppHandle,
    asset_ids: Vec<String>,
    project_path: String,
    preferred: HashMap<String, String>,
) -> Result<Vec<AddCheck>, String> {
    check_adds(
        &app.state::<AppState>(),
        asset_ids,
        &project_path,
        preferred,
    )
    .await
}

/// What adding each asset to the project would do. Changes nothing.
async fn check_adds(
    state: &AppState,
    asset_ids: Vec<String>,
    project_path: &str,
    preferred: HashMap<String, String>,
) -> Result<Vec<AddCheck>, String> {
    let project = require_unreal(project_for(project_path)?)?;
    let items = items_by_id(state)?;
    let mut out = Vec::new();
    for id in asset_ids {
        let item = items
            .get(&id)
            .ok_or_else(|| format!("Unknown asset {id}"))?;
        let selected = preferred.get(&id).cloned().unwrap_or_default();
        let (ver, needs_download) =
            choose_version(item, &selected, project.engine_version.as_deref());
        out.push(check_add(state, item, ver, needs_download, &project).await?);
    }
    Ok(out)
}

/// What adding this version of an asset to the project would do. Changes nothing.
pub async fn check_add(
    state: &AppState,
    item: &LibraryItem,
    ver: String,
    needs_download: bool,
    project: &UeProject,
) -> Result<AddCheck, String> {
    let check = check_versions(&ver, project.engine_version.as_deref());
    let conflicts = if needs_download {
        0
    } else {
        let src = crate::library::target_folder(state, &item.asset_id, &item.title, &ver)?
            .join("Content");
        let (s, d) = (src.clone(), PathBuf::from(&project.dir).join("Content"));
        tauri::async_runtime::spawn_blocking(move || plan_copy(&s, &d))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("Couldn't read {}: {e}", src.display()))?
            .conflicts
            .len()
    };
    Ok(AddCheck {
        asset_id: item.asset_id.clone(),
        title: item.title.clone(),
        message: version_warning(check, &ver, project.engine_version.as_deref()),
        use_version: ver,
        needs_download,
        version_check: check,
        conflicts,
    })
}

/// Queues a copy. False when the same one is already queued.
pub fn queue_copy(
    app: &AppHandle,
    job: DownloadJob,
    info: JobInfo,
    project: UeProject,
    policy: ConflictPolicy,
) -> bool {
    let (h, i) = (app.clone(), info.clone());
    enqueue_job(app, &info, move |tok| {
        run_copy(h, job, i, project, policy, tok)
    })
}

async fn run_copy(
    app: AppHandle,
    job: DownloadJob,
    info: JobInfo,
    project: UeProject,
    policy: ConflictPolicy,
    tok: CancellationToken,
) {
    match run_copy_inner(&app, &job, &info, &project, policy, &tok).await {
        Ok(msg) => emit(&app, &info, "done", 0, 0, 0, Some(msg)),
        Err(AppError::Cancelled) => emit(&app, &info, "cancelled", 0, 0, 0, None),
        Err(e) => emit(&app, &info, "failed", 0, 0, 0, Some(e.to_string())),
    }
}

async fn run_copy_inner(
    app: &AppHandle,
    job: &DownloadJob,
    info: &JobInfo,
    project: &UeProject,
    policy: ConflictPolicy,
    tok: &CancellationToken,
) -> Result<String, AppError> {
    // A complete cached copy is used as-is (no Epic round-trip, cache untouched);
    // missing or ◐ folders are downloaded/resumed first.
    let state = app.state::<AppState>();
    let cached =
        crate::library::target_folder(&state, &job.asset_id, &job.title, &job.engine_version)
            .map_err(AppError::Other)?;
    let folder = if needs_fetch(&cached) {
        ensure_downloaded(app, job, info, tok).await?
    } else {
        cached
    };
    let src = folder.join("Content");
    let dst = PathBuf::from(&project.dir).join("Content");
    emit(
        app,
        info,
        "copying",
        0,
        0,
        0,
        Some("Comparing files…".into()),
    );
    let (s, d) = (src.clone(), dst.clone());
    let plan = tauri::async_runtime::spawn_blocking(move || plan_copy(&s, &d))
        .await
        .map_err(|e| AppError::Other(e.to_string()))??;
    let tracker = Tracker::new(plan.total_bytes);
    emit(app, info, "copying", 0, plan.total_bytes, 0, None);
    let on_bytes = |n: u64| {
        tracker.add(
            app,
            info,
            "copying",
            crate::download::Advance::Transferred(n),
        )
    };
    let out = copy_files(&src, &dst, &plan, policy, tok, &on_bytes).await?;
    let mut msg = format!("Copied {} file(s)", out.copied);
    if plan.identical > 0 {
        msg += &format!(", {} already up to date", plan.identical);
    }
    if out.skipped_conflicts > 0 {
        msg += &format!(", kept {} differing file(s)", out.skipped_conflicts);
    }
    Ok(msg)
}

#[tauri::command(async)]
pub fn start_add_to_project(
    app: AppHandle,
    asset_ids: Vec<String>,
    project_path: String,
    preferred: HashMap<String, String>,
    policy: ConflictPolicy,
) -> Result<Vec<String>, String> {
    let state = app.state::<AppState>();
    let project = require_unreal(project_for(&project_path)?)?;
    let items = items_by_id(&state)?;
    let mut rejected = Vec::new();
    for (job, info) in prepare_copies(&items, &asset_ids, &preferred, &project)? {
        let id = info.asset_id.clone();
        if !queue_copy(&app, job, info, project.clone(), policy) {
            rejected.push(id);
        }
    }
    Ok(rejected)
}
