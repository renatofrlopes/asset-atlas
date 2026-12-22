//! Fab library listing, merged with local VaultCache state.
use crate::index::DownloadIndex;
use crate::vault::{LocalFolder, match_local};
use egs_api::api::types::fab_library::FabLibrary;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetVersion {
    pub artifact_id: String,
    pub engine_versions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub asset_id: String,
    pub namespace: String,
    pub title: String,
    pub thumbnail: Option<String>,
    /// Category names, e.g. "Medieval".
    pub categories: Vec<String>,
    pub versions: Vec<AssetVersion>,
    pub downloaded: Vec<String>,
    /// Engine versions whose folder exists but whose download never finished.
    pub incomplete: Vec<String>,
}

fn strip_ue(v: &str) -> String {
    v.strip_prefix("UE_").unwrap_or(v).to_string()
}

pub fn to_library_items(
    lib: &FabLibrary,
    local: &[LocalFolder],
    index: &DownloadIndex,
) -> Vec<LibraryItem> {
    let mut items: Vec<LibraryItem> = lib
        .results
        .iter()
        .map(|a| {
            let mine = match_local(&a.title, local);
            let mut downloaded: Vec<String> = mine
                .iter()
                .filter(|f| !f.incomplete)
                .map(|f| f.engine_version.clone())
                .collect();
            let mut incomplete: Vec<String> = mine
                .iter()
                .filter(|f| f.incomplete)
                .map(|f| f.engine_version.clone())
                .collect();
            for e in index.entries(&a.asset_id) {
                let complete = local.iter().any(|f| {
                    !f.incomplete
                        && f.path
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy() == e.folder)
                });
                if complete {
                    downloaded.push(e.engine_version.clone());
                }
            }
            incomplete.sort_by_key(|v| version_key(v));
            incomplete.dedup();
            downloaded.sort_by_key(|v| version_key(v));
            downloaded.dedup();
            let thumbnail = a
                .images
                .iter()
                .find(|i| i.type_field.contains("Thumbnail"))
                .or_else(|| a.images.first())
                .map(|i| i.url.clone());
            LibraryItem {
                asset_id: a.asset_id.clone(),
                namespace: a.asset_namespace.clone(),
                title: a.title.clone(),
                thumbnail,
                categories: a.categories.iter().filter_map(|c| c.name.clone()).collect(),
                versions: a
                    .project_versions
                    .iter()
                    .map(|p| AssetVersion {
                        artifact_id: p.artifact_id.clone(),
                        engine_versions: p.engine_versions.iter().map(|v| strip_ue(v)).collect(),
                    })
                    .collect(),
                downloaded,
                incomplete,
            }
        })
        .collect();
    items.sort_by_key(|i| i.title.to_lowercase());
    items
}

/// Parses "5.10" into (5, 10) for numeric comparison.
pub fn version_key(v: &str) -> (u32, u32) {
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub fn newest_engine(item: &LibraryItem) -> Option<(String, String)> {
    item.versions
        .iter()
        .flat_map(|v| {
            v.engine_versions
                .iter()
                .map(move |e| (v.artifact_id.clone(), e.clone()))
        })
        .max_by_key(|(_, e)| version_key(e))
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use egs_api::api::types::fab_library::{FabAsset, Image, ProjectVersion};
    use std::path::PathBuf;

    fn lib() -> FabLibrary {
        let mut a = FabAsset::default();
        a.asset_id = "id1".into();
        a.asset_namespace = "ns".into();
        a.title = "Junk Cars".into();
        a.categories = vec![egs_api::api::types::fab_library::Category {
            id: "c1".into(),
            name: Some("Medieval".into()),
        }];
        a.images = vec![
            Image {
                type_field: "Featured".into(),
                url: "f.png".into(),
                ..Default::default()
            },
            Image {
                type_field: "Thumbnail".into(),
                url: "t.png".into(),
                ..Default::default()
            },
        ];
        a.project_versions = vec![ProjectVersion {
            artifact_id: "art1".into(),
            engine_versions: vec!["UE_5.6".into(), "UE_5.7".into()],
            ..Default::default()
        }];
        let mut b = FabAsset::default();
        b.asset_id = "id2".into();
        b.title = "alpha pack".into();
        FabLibrary {
            results: vec![a, b],
            ..Default::default()
        }
    }

    #[test]
    fn maps_categories() {
        let items = to_library_items(&lib(), &[], &DownloadIndex::default());
        let junk = items.iter().find(|i| i.asset_id == "id1").unwrap();
        assert_eq!(junk.categories, ["Medieval"]);
    }

    #[test]
    fn maps_library_and_marks_downloaded() {
        let local = vec![
            LocalFolder {
                path: PathBuf::from("x"),
                title_key: "junkcars".into(),
                engine_version: "5.6".into(),
                incomplete: false,
            },
            LocalFolder {
                path: PathBuf::from("y"),
                title_key: "junkcars".into(),
                engine_version: "5.7".into(),
                incomplete: true,
            },
        ];
        let items = to_library_items(&lib(), &local, &DownloadIndex::default());
        assert_eq!(items[0].title, "alpha pack");
        let j = &items[1];
        assert_eq!(j.downloaded, vec!["5.6".to_string()]);
        assert_eq!(j.incomplete, vec!["5.7".to_string()]);
        assert_eq!(
            j.versions[0].engine_versions,
            vec!["5.6".to_string(), "5.7".to_string()]
        );
        assert_eq!(j.thumbnail.as_deref(), Some("t.png"));
        assert!(items[0].downloaded.is_empty());
    }

    #[test]
    fn index_marks_each_recorded_version() {
        // folders renamed so only the index links them to the asset
        let lf = |name: &str, ver: &str| LocalFolder {
            path: PathBuf::from("V:/").join(name),
            title_key: crate::vault::normalize(name),
            engine_version: ver.into(),
            incomplete: false,
        };
        let local = vec![lf("Cars A UE_5.6", "5.6"), lf("Cars B UE_5.7", "5.7")];
        let mut idx = DownloadIndex::default();
        for (ver, folder) in [("5.6", "Cars A UE_5.6"), ("5.7", "Cars B UE_5.7")] {
            idx.insert(
                "id1",
                crate::index::IndexEntry {
                    artifact_id: "art1".into(),
                    build_version: "b".into(),
                    engine_version: ver.into(),
                    folder: folder.into(),
                },
            );
        }
        let items = to_library_items(&lib(), &local, &idx);
        let cars = items.iter().find(|i| i.asset_id == "id1").unwrap();
        assert_eq!(cars.downloaded, vec!["5.6", "5.7"]);
    }

    #[test]
    fn newest_engine_numeric() {
        let item = LibraryItem {
            asset_id: "a".into(),
            namespace: "n".into(),
            title: "t".into(),
            thumbnail: None,
            categories: vec![],
            versions: vec![
                AssetVersion {
                    artifact_id: "A".into(),
                    engine_versions: vec!["5.9".into()],
                },
                AssetVersion {
                    artifact_id: "B".into(),
                    engine_versions: vec!["5.10".into(), "5.2".into()],
                },
            ],
            downloaded: vec![],
            incomplete: vec![],
        };
        assert_eq!(newest_engine(&item), Some(("B".into(), "5.10".into())));
    }
}

// ───────────────────────── Tauri commands ─────────────────────────

use crate::state::AppState;
use crate::vault::{detect_vault, scan_vault};
use std::path::PathBuf;
use tauri::State;

pub fn effective_vault(state: &AppState) -> Option<PathBuf> {
    let over = state.config.lock().unwrap().vault_override.clone();
    over.or_else(|| detect_vault(&crate::platform::EpicRoots::current()?))
}

fn cache_path(state: &AppState) -> PathBuf {
    state.data_dir.join("library.json")
}

pub fn load_cached_library(state: &AppState) -> Option<FabLibrary> {
    serde_json::from_str(&std::fs::read_to_string(cache_path(state)).ok()?).ok()
}

pub fn build_items(state: &AppState, lib: &FabLibrary) -> Vec<LibraryItem> {
    let local = effective_vault(state)
        .map(|v| scan_vault(&v))
        .unwrap_or_default();
    to_library_items(lib, &local, &DownloadIndex::load(&state.data_dir))
}

/// Existing local folder for this asset+version, or the launcher-style folder to create.
/// See [`crate::vault::resolve_folder`] for the rules (never shares a folder between two titles).
pub fn target_folder(
    state: &AppState,
    asset_id: &str,
    title: &str,
    engine_version: &str,
) -> Result<PathBuf, String> {
    let vault = effective_vault(state).ok_or("VaultCache folder is not set.")?;
    let folders = scan_vault(&vault);
    let index = DownloadIndex::load(&state.data_dir);
    let index_folder = index
        .get(asset_id, engine_version)
        .map(|e| e.folder.as_str());
    let key = crate::vault::normalize(title);
    let key_shared = load_cached_library(state).is_some_and(|lib| {
        lib.results
            .iter()
            .filter(|a| crate::vault::normalize(&a.title) == key)
            .count()
            > 1
    });
    Ok(crate::vault::resolve_folder(
        &vault,
        &folders,
        title,
        engine_version,
        index_folder,
        key_shared,
        crate::platform::Os::current(),
    ))
}

#[tauri::command]
pub async fn get_library(
    state: State<'_, AppState>,
    refresh: bool,
) -> Result<Vec<LibraryItem>, String> {
    if !refresh && let Some(lib) = load_cached_library(&state) {
        return Ok(build_items(&state, &lib));
    }
    let lib = fetch_library(&state).await?;
    Ok(build_items(&state, &lib))
}

/// Reads the whole library from Epic and saves it.
pub async fn fetch_library(state: &AppState) -> Result<FabLibrary, String> {
    let lib = {
        let mut egs = state.egs.lock().await;
        let account = crate::auth::ensure_session(state, &mut egs)
            .await
            .map_err(|e| e.to_string())?;
        egs.try_fab_library_items(account)
            .await
            .map_err(|e| format!("Could not load the Fab library: {e}"))?
    };
    let _ = crate::config::write_json(&state.data_dir, "library.json", &lib);
    Ok(lib)
}

/// The cached library with local state, without touching the Epic session (works signed out).
#[tauri::command(async)]
pub fn get_cached_library(state: State<'_, AppState>) -> Option<Vec<LibraryItem>> {
    load_cached_library(&state).map(|lib| build_items(&state, &lib))
}

#[tauri::command(async)]
pub fn get_vault(state: State<'_, AppState>) -> Option<String> {
    effective_vault(&state).map(|p| p.display().to_string())
}

#[tauri::command(async)]
pub fn set_vault(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.vault_override = Some(PathBuf::from(path));
    cfg.save(&state.data_dir).map_err(|e| e.to_string())
}
