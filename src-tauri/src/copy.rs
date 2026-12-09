//! Copying an asset's Content from the VaultCache into an Unreal project.
use crate::error::AppError;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub const COPY_CONCURRENCY: usize = 4;
pub const COPY_BLOCK: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VersionCheck {
    Same,
    AssetOlder,
    AssetNewer,
    Unknown,
}

pub fn check_versions(asset: &str, project: Option<&str>) -> VersionCheck {
    use crate::library::version_key;
    let Some(project) = project else {
        return VersionCheck::Unknown;
    };
    match version_key(asset).cmp(&version_key(project)) {
        std::cmp::Ordering::Less => VersionCheck::AssetOlder,
        std::cmp::Ordering::Greater => VersionCheck::AssetNewer,
        std::cmp::Ordering::Equal => VersionCheck::Same,
    }
}

/// The user-facing warning for a version mismatch (spec copy), or None when versions match.
pub fn version_warning(check: VersionCheck, asset: &str, project: Option<&str>) -> Option<String> {
    let p = project.unwrap_or("?");
    match check {
        VersionCheck::Same => None,
        VersionCheck::AssetOlder => Some(format!(
            "This asset is for UE {asset} and the project is UE {p}. The editor will try to upgrade it on load — usually works, but it might not."
        )),
        VersionCheck::AssetNewer => Some(format!(
            "Unreal can't load assets saved by a newer engine. Copying UE {asset} assets into a UE {p} project will most likely not work. Copy anyway?"
        )),
        VersionCheck::Unknown => {
            Some("Couldn't tell this project's engine version. Copy anyway?".to_string())
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyItem {
    /// Path relative to the Content folder, `/`-separated.
    pub rel: String,
    pub size: u64,
    pub conflict: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CopyPlan {
    pub files: Vec<CopyItem>,
    pub total_bytes: u64,
    pub identical: usize,
    pub conflicts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    Overwrite,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CopyOutcome {
    pub copied: usize,
    pub skipped_conflicts: usize,
}

pub(crate) fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, u64)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let ft = e.file_type()?;
        if ft.is_dir() {
            walk(&e.path(), base, out)?;
        } else if ft.is_file() {
            let name = e.file_name().to_string_lossy().to_string();
            if name == crate::vault::INCOMPLETE_MARKER || name.ends_with(".part") {
                continue;
            }
            let rel = e
                .path()
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, e.metadata()?.len()));
        }
    }
    Ok(())
}

pub fn plan_copy(src_content: &Path, dst_content: &Path) -> std::io::Result<CopyPlan> {
    use crate::verify::sha1_file;
    let mut found = Vec::new();
    walk(src_content, src_content, &mut found)?;
    found.sort();
    let mut plan = CopyPlan::default();
    for (rel, size) in found {
        let dst = dst_content.join(&rel);
        let conflict = match std::fs::metadata(&dst) {
            Err(_) => false,
            Ok(m) if m.len() == size && sha1_file(&dst)? == sha1_file(&src_content.join(&rel))? => {
                plan.identical += 1;
                continue;
            }
            Ok(_) => true,
        };
        if conflict {
            plan.conflicts.push(rel.clone());
        }
        plan.total_bytes += size;
        plan.files.push(CopyItem {
            rel,
            size,
            conflict,
        });
    }
    Ok(plan)
}

/// Copies `src` to `dst` via `dst.part` in blocks, checking `cancel` between blocks;
/// `on_block` is called with each block's size. On cancel or error the `.part` is removed.
pub async fn copy_one_with(
    src: &Path,
    dst: &Path,
    cancel: &CancellationToken,
    on_block: &(dyn Fn(u64) + Send + Sync),
) -> Result<(), AppError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if let Some(parent) = dst.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = dst.with_file_name(format!(
        "{}.part",
        dst.file_name().unwrap().to_string_lossy()
    ));
    let result: Result<(), AppError> = async {
        let mut input = tokio::fs::File::open(src).await?;
        let mut output = tokio::fs::File::create(&part).await?;
        let mut buf = vec![0u8; COPY_BLOCK];
        loop {
            if cancel.is_cancelled() {
                return Err(AppError::Cancelled);
            }
            let n = input.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n]).await?;
            on_block(n as u64);
        }
        output.flush().await?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => {
            tokio::fs::rename(&part, dst).await?;
            Ok(())
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&part).await;
            Err(e)
        }
    }
}

pub async fn copy_files(
    src_content: &Path,
    dst_content: &Path,
    plan: &CopyPlan,
    policy: ConflictPolicy,
    cancel: &CancellationToken,
    on_bytes: &(dyn Fn(u64) + Send + Sync),
) -> Result<CopyOutcome, AppError> {
    use futures::StreamExt;
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let mut out = CopyOutcome::default();
    let todo: Vec<&CopyItem> = plan
        .files
        .iter()
        .filter(|f| {
            let skip = f.conflict && policy == ConflictPolicy::Skip;
            if skip {
                out.skipped_conflicts += 1;
            }
            !skip
        })
        .collect();
    let one = |f: &CopyItem| {
        let (src, dst) = (src_content.join(&f.rel), dst_content.join(&f.rel));
        async move { copy_one_with(&src, &dst, cancel, on_bytes).await }
    };
    let mut running = futures::stream::FuturesUnordered::new();
    let mut upcoming = todo.into_iter();
    for f in upcoming.by_ref().take(COPY_CONCURRENCY) {
        running.push(one(f));
    }
    let mut first_err = None;
    while let Some(r) = running.next().await {
        match r {
            Ok(()) => out.copied += 1,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
        if first_err.is_none()
            && let Some(f) = upcoming.next()
        {
            running.push(one(f));
        }
    }
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    first_err.map_or(Ok(out), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn put(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    /// src: a (same in dst), b (differs in dst), c (new); plus marker and .part that must be ignored.
    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("cache/Pack UE_5.7/Content");
        let dst = d.path().join("My Project ü/Content");
        put(&src, "Pack/a.uasset", b"same");
        put(&src, "Pack/Sub Dir/b.uasset", b"cache-version");
        put(&src, "Pack/Deep/Er/c.umap", b"brand new");
        put(&src, "Pack/x.uasset.part", b"partial");
        put(src.parent().unwrap(), crate::vault::INCOMPLETE_MARKER, b"");
        put(&src, crate::vault::INCOMPLETE_MARKER, b"");
        put(&dst, "Pack/a.uasset", b"same");
        put(&dst, "Pack/Sub Dir/b.uasset", b"project-edited!");
        (d, src, dst)
    }

    #[test]
    fn version_check_cases() {
        assert_eq!(check_versions("5.7", Some("5.8")), VersionCheck::AssetOlder);
        assert_eq!(check_versions("5.8", Some("5.6")), VersionCheck::AssetNewer);
        assert_eq!(
            check_versions("5.10", Some("5.9")),
            VersionCheck::AssetNewer
        );
        assert_eq!(check_versions("5.8", Some("5.8")), VersionCheck::Same);
        assert_eq!(check_versions("5.8", None), VersionCheck::Unknown);
    }

    #[test]
    fn plan_detects_identical_and_conflicts() {
        let (_d, src, dst) = fixture();
        let plan = plan_copy(&src, &dst).unwrap();
        let mut rels: Vec<(String, bool)> = plan
            .files
            .iter()
            .map(|f| (f.rel.clone(), f.conflict))
            .collect();
        rels.sort();
        assert_eq!(
            rels,
            vec![
                ("Pack/Deep/Er/c.umap".to_string(), false),
                ("Pack/Sub Dir/b.uasset".to_string(), true)
            ]
        );
        assert_eq!(plan.identical, 1);
        assert_eq!(plan.conflicts, vec!["Pack/Sub Dir/b.uasset".to_string()]);
        assert_eq!(plan.total_bytes, 13 + 9);
    }

    #[test]
    fn plan_ignores_marker_and_part() {
        let (_d, src, dst) = fixture();
        let plan = plan_copy(&src, &dst).unwrap();
        assert!(
            plan.files
                .iter()
                .all(|f| !f.rel.ends_with(".part")
                    && !f.rel.contains(crate::vault::INCOMPLETE_MARKER))
        );
    }

    #[tokio::test]
    async fn copies_into_nested_dirs_with_spaces() {
        let (_d, src, dst) = fixture();
        let plan = plan_copy(&src, &dst).unwrap();
        let out = copy_files(
            &src,
            &dst,
            &plan,
            ConflictPolicy::Overwrite,
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(
            fs::read(dst.join("Pack/Deep/Er/c.umap")).unwrap(),
            b"brand new"
        );
        assert_eq!(out.copied, 2);
        assert!(!dst.join("Pack/x.uasset.part").exists());
        assert!(!dst.join("Pack/Deep/Er/c.umap.part").exists());
        assert!(!dst.join(crate::vault::INCOMPLETE_MARKER).exists());
        assert!(
            fs::metadata(src.join("Pack/a.uasset")).is_ok(),
            "source untouched"
        );
    }

    #[tokio::test]
    async fn skip_policy_keeps_differing_files() {
        let (_d, src, dst) = fixture();
        let plan = plan_copy(&src, &dst).unwrap();
        let bytes = std::sync::atomic::AtomicU64::new(0);
        let on = |n: u64| {
            bytes.fetch_add(n, std::sync::atomic::Ordering::SeqCst);
        };
        let out = copy_files(
            &src,
            &dst,
            &plan,
            ConflictPolicy::Skip,
            &CancellationToken::new(),
            &on,
        )
        .await
        .unwrap();
        assert_eq!(
            out,
            CopyOutcome {
                copied: 1,
                skipped_conflicts: 1
            }
        );
        assert_eq!(
            fs::read(dst.join("Pack/Sub Dir/b.uasset")).unwrap(),
            b"project-edited!"
        );
        assert_eq!(bytes.load(std::sync::atomic::Ordering::SeqCst), 9);
    }

    #[tokio::test]
    async fn overwrite_policy_replaces() {
        let (_d, src, dst) = fixture();
        let plan = plan_copy(&src, &dst).unwrap();
        copy_files(
            &src,
            &dst,
            &plan,
            ConflictPolicy::Overwrite,
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(
            fs::read(dst.join("Pack/Sub Dir/b.uasset")).unwrap(),
            b"cache-version"
        );
    }

    #[tokio::test]
    async fn cancel_mid_copy_stops_and_cleans_up() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("big.bin");
        fs::write(&src, vec![7u8; COPY_BLOCK * 3 + 5]).unwrap();
        let dst = d.path().join("out/big.bin");
        let tok = CancellationToken::new();
        let blocks = std::sync::atomic::AtomicUsize::new(0);
        let t2 = tok.clone();
        let r = copy_one_with(&src, &dst, &tok, &|_| {
            if blocks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                t2.cancel();
            }
        })
        .await;
        assert_eq!(r, Err(AppError::Cancelled));
        assert_eq!(
            blocks.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "stopped after the first block"
        );
        assert!(!dst.exists());
        assert!(!d.path().join("out/big.bin.part").exists());
    }

    #[tokio::test]
    async fn chunked_copy_is_exact() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("f.bin");
        let data: Vec<u8> = (0..COPY_BLOCK * 2 + 123).map(|i| (i % 251) as u8).collect();
        fs::write(&src, &data).unwrap();
        let dst = d.path().join("g.bin");
        copy_one_with(&src, &dst, &CancellationToken::new(), &|_| {})
            .await
            .unwrap();
        assert_eq!(fs::read(&dst).unwrap(), data);
    }

    #[tokio::test]
    async fn cancel_leaves_no_partial_real_files() {
        let (_d, src, dst) = fixture();
        let plan = plan_copy(&src, &dst).unwrap();
        let tok = CancellationToken::new();
        tok.cancel();
        let r = copy_files(&src, &dst, &plan, ConflictPolicy::Overwrite, &tok, &|_| {}).await;
        assert_eq!(r, Err(AppError::Cancelled));
        assert!(!dst.join("Pack/Deep/Er/c.umap").exists());
        assert_eq!(
            fs::read(dst.join("Pack/Sub Dir/b.uasset")).unwrap(),
            b"project-edited!"
        );
    }
}
