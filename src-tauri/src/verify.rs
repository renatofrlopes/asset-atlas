//! Manifest-based verification of a downloaded asset folder.
use crate::library::LibraryItem;
use crate::manifest::ManifestFile;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FileStatus {
    Ok,
    Missing,
    SizeMismatch { expected: u64, actual: u64 },
    HashMismatch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub folder: String,
    pub total: usize,
    pub ok: usize,
    pub bad: Vec<(String, FileStatus)>,
}

pub fn sha1_file(path: &Path) -> std::io::Result<String> {
    use sha1::{Digest, Sha1};
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn check_file(root: &Path, f: &ManifestFile) -> FileStatus {
    // Paths escaping the asset folder are never read (download refuses them too).
    let Ok(p) = crate::download::safe_join(root, &f.path) else {
        return FileStatus::Missing;
    };
    let Ok(meta) = std::fs::metadata(&p) else {
        return FileStatus::Missing;
    };
    if meta.len() != f.size {
        return FileStatus::SizeMismatch {
            expected: f.size,
            actual: meta.len(),
        };
    }
    match sha1_file(&p) {
        Ok(h) if h.eq_ignore_ascii_case(&f.sha1) => FileStatus::Ok,
        Ok(_) => FileStatus::HashMismatch,
        Err(_) => FileStatus::Missing,
    }
}

pub fn verify_folder(
    root: &Path,
    files: &[ManifestFile],
    progress: impl Fn(usize, usize),
) -> VerifyReport {
    let mut bad = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let status = check_file(root, f);
        if status != FileStatus::Ok {
            bad.push((f.path.clone(), status));
        }
        progress(i + 1, files.len());
    }
    VerifyReport {
        folder: root.display().to_string(),
        total: files.len(),
        ok: files.len() - bad.len(),
        bad,
    }
}

pub fn pick_version_for_folder(item: &LibraryItem, engine_version: &str) -> Option<String> {
    item.versions
        .iter()
        .find(|v| v.engine_versions.iter().any(|e| e == engine_version))
        .map(|v| v.artifact_id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::AssetVersion;
    use sha1::{Digest, Sha1};
    use std::fs;

    fn mf(path: &str, data: &[u8]) -> ManifestFile {
        ManifestFile {
            path: path.into(),
            sha1: hex::encode(Sha1::digest(data)),
            size: data.len() as u64,
            parts: vec![],
        }
    }

    #[test]
    fn check_file_never_reads_outside_root() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("asset");
        fs::create_dir_all(&root).unwrap();
        fs::write(d.path().join("outside.bin"), b"secret").unwrap();
        assert_eq!(
            check_file(&root, &mf("../outside.bin", b"secret")),
            FileStatus::Missing
        );
    }

    fn setup() -> (tempfile::TempDir, Vec<ManifestFile>) {
        let d = tempfile::tempdir().unwrap();
        let files = vec![
            mf("Content/a.bin", b"hello world"),
            mf("Content/sub/b.bin", b"abcdef"),
            mf("Content/c.bin", b"xyz"),
        ];
        for (f, data) in files.iter().zip([&b"hello world"[..], b"abcdef", b"xyz"]) {
            let p = d.path().join(&f.path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, data).unwrap();
        }
        (d, files)
    }

    #[test]
    fn sha1_matches_known_value() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha1_file(&p).unwrap(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn verify_all_ok() {
        let (d, files) = setup();
        let calls = std::cell::Cell::new(0);
        let r = verify_folder(d.path(), &files, |_, _| calls.set(calls.get() + 1));
        assert_eq!((r.total, r.ok), (3, 3));
        assert!(r.bad.is_empty());
        assert!(calls.get() >= 3);
    }

    #[test]
    fn verify_reports_missing_size_and_hash() {
        let (d, files) = setup();
        fs::remove_file(d.path().join("Content/a.bin")).unwrap();
        fs::write(d.path().join("Content/sub/b.bin"), b"abc").unwrap();
        fs::write(d.path().join("Content/c.bin"), b"xyZ").unwrap();
        let r = verify_folder(d.path(), &files, |_, _| {});
        assert_eq!(r.ok, 0);
        assert_eq!(
            bad_bytes(&r, &files),
            files.iter().map(|f| f.size).sum::<u64>()
        );
        assert_eq!(
            r.bad,
            vec![
                ("Content/a.bin".to_string(), FileStatus::Missing),
                (
                    "Content/sub/b.bin".to_string(),
                    FileStatus::SizeMismatch {
                        expected: 6,
                        actual: 3
                    }
                ),
                ("Content/c.bin".to_string(), FileStatus::HashMismatch),
            ]
        );
    }

    #[test]
    fn verify_uses_folder_version() {
        let item = LibraryItem {
            asset_id: "a".into(),
            namespace: "n".into(),
            title: "t".into(),
            thumbnail: None,
            categories: vec![],
            versions: vec![
                AssetVersion {
                    artifact_id: "A".into(),
                    engine_versions: vec!["5.6".into()],
                },
                AssetVersion {
                    artifact_id: "B".into(),
                    engine_versions: vec!["5.7".into()],
                },
            ],
            downloaded: vec!["5.6".into()],
            incomplete: vec![],
        };
        assert_eq!(pick_version_for_folder(&item, "5.6"), Some("A".into()));
        assert_eq!(pick_version_for_folder(&item, "4.27"), None);
    }
}

// ───────────────────────── Tauri commands ─────────────────────────

use crate::state::AppState;
use tauri::{AppHandle, Emitter, Manager};

/// Resolves the library item, artifact and local folder for an asset + engine version.
pub fn resolve_local(
    state: &AppState,
    asset_id: &str,
    engine_version: &str,
) -> Result<(LibraryItem, String, std::path::PathBuf), String> {
    let lib = crate::library::load_cached_library(state).ok_or("Library not loaded yet.")?;
    let item = crate::library::build_items(state, &lib)
        .into_iter()
        .find(|i| i.asset_id == asset_id)
        .ok_or("Asset not found in library.")?;
    let artifact = pick_version_for_folder(&item, engine_version)
        .ok_or_else(|| format!("This asset has no build for UE {engine_version}."))?;
    let folder = crate::library::target_folder(state, &item.asset_id, &item.title, engine_version)?;
    Ok((item, artifact, folder))
}

#[tauri::command]
pub async fn verify_asset(
    app: AppHandle,
    asset_id: String,
    engine_version: String,
) -> Result<VerifyReport, String> {
    let (h, id) = (app.clone(), asset_id.clone());
    let progress = move |done, total| {
        if done == total || done % 25 == 0 {
            let _ = h.emit(
                "verify-progress",
                serde_json::json!({"assetId": id, "done": done, "total": total}),
            );
        }
    };
    verify_local(
        &app.state::<AppState>(),
        &asset_id,
        &engine_version,
        progress,
    )
    .await
    .map(|(report, _)| report)
}

/// Checks a downloaded asset against Fab's file list. Returns the report and the size of the
/// bad files.
pub async fn verify_local(
    state: &AppState,
    asset_id: &str,
    engine_version: &str,
    progress: impl Fn(usize, usize) + Send + 'static,
) -> Result<(VerifyReport, u64), String> {
    let (item, artifact, folder) = resolve_local(state, asset_id, engine_version)?;
    {
        let mut egs = state.egs.lock().await;
        crate::auth::ensure_session(state, &mut egs)
            .await
            .map_err(|e| e.to_string())?;
    }
    let manifest =
        crate::manifest::fetch_manifest(&state.egs, &artifact, &item.namespace, &item.asset_id)
            .await
            .map_err(|e| e.to_string())?;
    crate::sizes::record(state, &artifact, &manifest);
    tauri::async_runtime::spawn_blocking(move || {
        let report = verify_folder(&folder, &manifest.files, progress);
        if report.bad.is_empty() {
            // A fully verified folder is complete, even if an earlier download was interrupted.
            let _ = std::fs::remove_file(folder.join(crate::vault::INCOMPLETE_MARKER));
        }
        let bytes = bad_bytes(&report, &manifest.files);
        (report, bytes)
    })
    .await
    .map_err(|e| e.to_string())
}

/// What repairing the report's bad files would fetch again.
pub fn bad_bytes(report: &VerifyReport, files: &[ManifestFile]) -> u64 {
    let bad: std::collections::HashSet<&str> = report.bad.iter().map(|(p, _)| p.as_str()).collect();
    files
        .iter()
        .filter(|f| bad.contains(f.path.as_str()))
        .map(|f| f.size)
        .sum()
}
