//! Cached asset sizes (per artifact), filled from manifests.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SizeInfo {
    pub install: u64,
    pub download: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SizeCache(pub HashMap<String, SizeInfo>);

impl SizeCache {
    pub fn load(dir: &Path) -> SizeCache {
        std::fs::read_to_string(dir.join("sizes.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::config::write_json(dir, "sizes.json", self)
    }
}

// ───────────────────────── Tauri integration ─────────────────────────

use crate::manifest::AssetManifest;
use crate::state::AppState;
use tauri::State;

pub fn record(state: &AppState, artifact_id: &str, m: &AssetManifest) -> SizeInfo {
    let info = SizeInfo {
        install: m.total_size(),
        download: m.download_size,
    };
    let _g = state.index_lock.lock().unwrap();
    let mut c = SizeCache::load(&state.data_dir);
    if c.0.get(artifact_id) != Some(&info) {
        c.0.insert(artifact_id.to_string(), info);
        let _ = c.save(&state.data_dir);
    }
    info
}

#[tauri::command]
pub fn get_cached_sizes(state: State<'_, AppState>) -> HashMap<String, SizeInfo> {
    SizeCache::load(&state.data_dir).0
}

#[tauri::command]
pub async fn get_asset_size(
    state: State<'_, AppState>,
    asset_id: String,
    namespace: String,
    artifact_id: String,
) -> Result<SizeInfo, String> {
    if let Some(s) = SizeCache::load(&state.data_dir).0.get(&artifact_id) {
        return Ok(*s);
    }
    let m = {
        let mut egs = state.egs.lock().await;
        crate::auth::ensure_session(&state, &mut egs)
            .await
            .map_err(|e| e.to_string())?;
        crate::manifest::fetch_manifest_once(&*egs, &artifact_id, &namespace, &asset_id)
            .await
            .map_err(|e| e.to_string())?
    };
    Ok(record(&state, &artifact_id, &m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert!(SizeCache::load(d.path()).0.is_empty());
        let mut c = SizeCache::default();
        c.0.insert(
            "art".into(),
            SizeInfo {
                install: 100,
                download: 40,
            },
        );
        c.save(d.path()).unwrap();
        assert_eq!(SizeCache::load(d.path()), c);
    }
}
