//! "Add to project" for free assets: where they go in an Unreal, Unity or Godot project, which
//! files are copied, and which normal maps are converted on the way.
use crate::copy::{ConflictPolicy, copy_one_with};
use crate::error::AppError;
use crate::normals::FlipError;
use crate::projects::{Engine, UeProject};
use crate::sources::{LibraryId, folder};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Where an asset goes inside a project; each engine imports files placed there.
pub fn dest_dir(p: &UeProject, lib: LibraryId, id: &str) -> PathBuf {
    let dir = PathBuf::from(&p.dir);
    match p.engine {
        Engine::Unreal => dir.join("Content/AssetAtlas").join(lib.folder()).join(id),
        Engine::Unity => dir.join("Assets/AssetAtlas").join(lib.folder()).join(id),
        Engine::Godot => dir.join("assetatlas").join(lib.key()).join(id),
    }
}

/// Normal-map convention: DirectX (green down) or OpenGL (green up).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Dx,
    Gl,
}

/// Unreal uses DirectX normals; Unity and Godot use OpenGL normals.
pub fn wanted(e: Engine) -> Style {
    match e {
        Engine::Unreal => Style::Dx,
        Engine::Unity | Engine::Godot => Style::Gl,
    }
}

const TOKENS: [&str; 2] = ["nor_", "normal"];

/// Byte range of the `dx`/`gl` suffix of a style token in `name`, and the style.
fn token(name: &str) -> Option<(usize, Style)> {
    let lower = name.to_ascii_lowercase();
    for t in TOKENS {
        for (i, _) in lower.match_indices(t) {
            let at = i + t.len();
            match lower.get(at..at + 2) {
                Some("dx") => return Some((at, Style::Dx)),
                Some("gl") => return Some((at, Style::Gl)),
                _ => {}
            }
        }
    }
    None
}

/// The normal-map style a file name says it holds (`nor_dx`, `NormalGL`, ...), if any.
pub fn style_of(file_name: &str) -> Option<Style> {
    token(file_name).map(|(_, s)| s)
}

/// One file to put in the project: `src` and `dst` are relative and `/`-separated.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub src: String,
    pub dst: String,
    /// Write `dst` with the green channel inverted (DirectX <-> OpenGL).
    pub flip: bool,
}

/// Model files that refer to their textures by name (engines import these; `.blend` is left
/// out: ambientCG ships one with every material).
const MODEL_EXTS: [&str; 4] = ["fbx", "gltf", "glb", "obj"];

fn split_ext(path: &str) -> (&str, &str) {
    let name_at = path.rfind('/').map_or(0, |i| i + 1);
    match path[name_at..].rfind('.') {
        Some(d) => (&path[..name_at + d], &path[name_at + d + 1..]),
        None => (path, ""),
    }
}

/// `path` with its style token switched to the other style, keeping the token's letter case.
fn swap_style(path: &str) -> String {
    let name_at = path.rfind('/').map_or(0, |i| i + 1);
    let Some((at, style)) = token(&path[name_at..]) else {
        return path.to_string();
    };
    let at = name_at + at;
    let upper = path[at..at + 2].chars().all(|c| c.is_ascii_uppercase());
    let new = match (style, upper) {
        (Style::Dx, false) => "gl",
        (Style::Dx, true) => "GL",
        (Style::Gl, false) => "dx",
        (Style::Gl, true) => "DX",
    };
    format!("{}{new}{}", &path[..at], &path[at + 2..])
}

/// What to copy from a size folder (`files`: relative paths) into a project for `e`.
/// The app's marker files are left out; normal maps are matched to the engine's style.
pub fn plan_actions(files: &[String], e: Engine) -> Vec<Action> {
    let is_model = files
        .iter()
        .any(|f| MODEL_EXTS.contains(&split_ext(f).1.to_ascii_lowercase().as_str()));
    let stems: std::collections::HashSet<String> = files
        .iter()
        .map(|f| split_ext(f).0.to_ascii_lowercase())
        .collect();
    let want = wanted(e);
    let mut out = Vec::new();
    for f in files {
        let name = f.rsplit('/').next().unwrap_or(f);
        // `.blend` (ambientCG ships one with every material): Unity and Godot try to import it
        // through Blender and report errors; Unreal ignores it.
        if name == folder::DONE
            || name == folder::INCOMPLETE
            || split_ext(f).1.eq_ignore_ascii_case("blend")
        {
            continue;
        }
        let same = |dst: String, flip| Action {
            src: f.clone(),
            dst,
            flip,
        };
        match style_of(name) {
            Some(s) if s != want => {
                let other = swap_style(f);
                if stems.contains(&split_ext(&other).0.to_ascii_lowercase()) {
                    continue; // the engine's own style is in the folder too
                }
                if is_model {
                    out.push(same(f.clone(), true));
                } else {
                    let (stem, ext) = split_ext(&other);
                    let ext = match ext.to_ascii_lowercase().as_str() {
                        "jpg" | "jpeg" => "png".to_string(),
                        _ => ext.to_string(),
                    };
                    out.push(same(format!("{stem}.{ext}"), true));
                }
            }
            _ => out.push(same(f.clone(), false)),
        }
    }
    out
}

/// Which downloaded size to copy: the size the setting resolves to if it's downloaded, else the
/// downloaded size closest to it (the larger on a tie). `None`: nothing downloaded, so download.
pub fn choose_size(state: Option<&folder::AssetState>, resolved: &str) -> Option<String> {
    let done = &state?.complete;
    if done.iter().any(|s| s == resolved) {
        return Some(resolved.to_string());
    }
    let size_num = crate::sources::size_num;
    match size_num(resolved) {
        Some(want) => done
            .iter()
            .filter_map(|s| size_num(s).map(|n| (n, s)))
            .min_by_key(|(n, _)| (n.abs_diff(want), std::cmp::Reverse(*n)))
            .map(|(_, s)| s.clone())
            .or_else(|| done.first().cloned()),
        None => done.first().cloned(),
    }
}

/// What adding an asset to a project will do. `actions` excludes files already up to date.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FreeCopyPlan {
    pub actions: Vec<Action>,
    /// Destination paths that exist with different content.
    pub conflicts: Vec<String>,
    pub identical: usize,
    pub total_bytes: u64,
}

/// Compares the size folder `src` with the project folder `dst` for engine `e`.
/// A plain file is up to date when size and SHA-1 match; a converted normal map when it is
/// non-empty and not older than its source.
pub fn plan_free_copy(src: &Path, dst: &Path, e: Engine) -> std::io::Result<FreeCopyPlan> {
    use crate::verify::sha1_file;
    let mut found = Vec::new();
    crate::copy::walk(src, src, &mut found)?;
    found.sort();
    let sizes: std::collections::HashMap<String, u64> = found.iter().cloned().collect();
    let files: Vec<String> = found.into_iter().map(|(r, _)| r).collect();
    let mut plan = FreeCopyPlan::default();
    for a in plan_actions(&files, e) {
        let (s, d) = (src.join(&a.src), dst.join(&a.dst));
        let size = sizes.get(&a.src).copied().unwrap_or(0);
        if let Ok(m) = std::fs::metadata(&d) {
            let same = if a.flip {
                m.len() > 0 && m.modified()? >= std::fs::metadata(&s)?.modified()?
            } else {
                m.len() == size && sha1_file(&d)? == sha1_file(&s)?
            };
            if same {
                plan.identical += 1;
                continue;
            }
            plan.conflicts.push(a.dst.clone());
        }
        plan.total_bytes += size;
        plan.actions.push(a);
    }
    Ok(plan)
}

/// Carries out `plan`: plain files are block-copied, normal maps flipped. A normal map that
/// can't be converted is copied unchanged under its own name. Returns (copied, unconverted).
pub async fn copy_actions(
    src: &Path,
    dst: &Path,
    plan: &FreeCopyPlan,
    policy: ConflictPolicy,
    tok: &CancellationToken,
    on_bytes: &(dyn Fn(u64) + Send + Sync),
) -> Result<(usize, usize), AppError> {
    let (mut copied, mut unconverted) = (0, 0);
    for a in &plan.actions {
        if tok.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        if policy == ConflictPolicy::Skip && plan.conflicts.contains(&a.dst) {
            continue;
        }
        let (s, d) = (src.join(&a.src), dst.join(&a.dst));
        if a.flip {
            if let Some(parent) = d.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let (fs, fd) = (s.clone(), d.clone());
            let res = tokio::task::spawn_blocking(move || crate::normals::flip_green(&fs, &fd))
                .await
                .map_err(|e| AppError::Other(e.to_string()))?;
            match res {
                Ok(()) => on_bytes(tokio::fs::metadata(&s).await?.len()),
                Err(FlipError::Io(e)) => return Err(e.into()),
                Err(_) => {
                    unconverted += 1;
                    copy_one_with(&s, &dst.join(&a.src), tok, on_bytes).await?;
                }
            }
        } else {
            copy_one_with(&s, &d, tok, on_bytes).await?;
        }
        copied += 1;
    }
    Ok((copied, unconverted))
}

fn engine_name(e: Engine) -> &'static str {
    match e {
        Engine::Unreal => "Unreal",
        Engine::Unity => "Unity",
        Engine::Godot => "Godot",
    }
}

/// The note shown when an asset has been added to project `name`.
pub fn done_message(name: &str, e: Engine, unconverted: usize) -> String {
    let mut m = match e {
        Engine::Unreal => format!(
            "Added to {name}. Unreal will offer to import it: now if it's open, otherwise at its next start."
        ),
        Engine::Unity | Engine::Godot => {
            format!("Added to {name}. It's imported when you switch back to the editor.")
        }
    };
    if unconverted > 0 {
        m += &format!(
            " {unconverted} normal map(s) couldn't be converted for {}.",
            engine_name(e)
        );
    }
    m
}

// ───────────────────────── Tauri commands ─────────────────────────

use crate::download::{Advance, JobInfo, Tracker, emit, enqueue_job};
use crate::sources::{CatalogItem, catalog, commands as free};
use crate::state::AppState;
use serde::Serialize;
use tauri::{AppHandle, Manager};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeAddCheck {
    /// The size that will be copied (downloaded first when `needs_download`).
    pub size: String,
    pub needs_download: bool,
    /// Files in the project that differ from the ones to be copied.
    pub conflicts: usize,
}

/// Everything an add needs, worked out the same way by the check and the start.
struct Prepared {
    lib: LibraryId,
    item: CatalogItem,
    root: PathBuf,
    project: UeProject,
    /// `Some`: a downloaded size to copy. `None`: download the setting's size first.
    have: Option<String>,
    /// The size the setting resolves to for this asset.
    resolved: String,
}

fn prepare(state: &AppState, lib: &str, id: &str, project_path: &str) -> Result<Prepared, String> {
    let lib = free::parse_lib(lib)?;
    let root = free::free_root(state).ok_or("noFolder")?;
    let project = crate::add::project_for(project_path).map_err(|_| "Unknown project.")?;
    let item = catalog::load(&state.data_dir, lib)
        .and_then(|c| c.items.into_iter().find(|i| i.id == id))
        .ok_or_else(|| format!("{id} isn't in the {} list; refresh it", lib.folder()))?;
    let setting = state.config.lock().unwrap().free_size.clone();
    let resolved = crate::sources::resolve_size(&item.sizes, &setting).unwrap_or(setting);
    let have = choose_size(folder::scan(&root, lib).get(id), &resolved);
    Ok(Prepared {
        lib,
        item,
        root,
        project,
        have,
        resolved,
    })
}

fn size_folder(p: &Prepared, size: &str) -> Result<PathBuf, AppError> {
    folder::size_dir(&p.root, p.lib, &p.item.id, size)
}

#[tauri::command]
pub async fn check_free_add(
    app: AppHandle,
    lib: String,
    id: String,
    project_path: String,
) -> Result<FreeAddCheck, String> {
    check_free(&app.state::<AppState>(), &lib, &id, &project_path).await
}

/// What adding a free asset to the project would do. Changes nothing.
pub async fn check_free(
    state: &AppState,
    lib: &str,
    id: &str,
    project_path: &str,
) -> Result<FreeAddCheck, String> {
    let p = prepare(state, lib, id, project_path)?;
    let Some(size) = p.have.clone() else {
        return Ok(FreeAddCheck {
            size: p.resolved,
            needs_download: true,
            conflicts: 0,
        });
    };
    let src = size_folder(&p, &size).map_err(|e| e.to_string())?;
    let dst = dest_dir(&p.project, p.lib, &p.item.id);
    let engine = p.project.engine;
    let plan = tauri::async_runtime::spawn_blocking(move || plan_free_copy(&src, &dst, engine))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Couldn't compare files: {e}"))?;
    Ok(FreeAddCheck {
        size,
        needs_download: false,
        conflicts: plan.conflicts.len(),
    })
}

/// Queues adding a free asset to a project. False when the same add is already queued.
#[tauri::command]
pub async fn start_free_add(
    app: AppHandle,
    lib: String,
    id: String,
    project_path: String,
    policy: ConflictPolicy,
) -> Result<bool, String> {
    queue_free_add(&app, &lib, &id, &project_path, policy)
}

/// The queue key of adding a free asset to a project.
pub fn add_key(lib: LibraryId, id: &str, project: &UeProject) -> String {
    format!("freecopy:{}:{id}:{}", lib.key(), project.dir)
}

/// See [`start_free_add`].
pub fn queue_free_add(
    app: &AppHandle,
    lib: &str,
    id: &str,
    project_path: &str,
    policy: ConflictPolicy,
) -> Result<bool, String> {
    let p = prepare(&app.state::<AppState>(), lib, id, project_path)?;
    let info = JobInfo {
        key: add_key(p.lib, &p.item.id, &p.project),
        kind: "freeCopy",
        target: Some(p.project.name.clone()),
        asset_id: p.item.id.clone(),
        title: p.item.title.clone(),
        engine_version: p.have.clone().unwrap_or_else(|| p.resolved.clone()),
    };
    let (h, i) = (app.clone(), info.clone());
    Ok(enqueue_job(app, &info, move |tok| {
        run_free_add(h, p, policy, i, tok)
    }))
}

async fn run_free_add(
    app: AppHandle,
    p: Prepared,
    policy: ConflictPolicy,
    info: JobInfo,
    tok: CancellationToken,
) {
    match free_add(&app, &p, policy, &info, &tok).await {
        Ok(msg) => emit(&app, &info, "done", 0, 0, 0, Some(msg)),
        Err(AppError::Cancelled) => emit(&app, &info, "cancelled", 0, 0, 0, None),
        Err(e) => emit(&app, &info, "failed", 0, 0, 0, Some(e.to_string())),
    }
}

async fn free_add(
    app: &AppHandle,
    p: &Prepared,
    policy: ConflictPolicy,
    info: &JobInfo,
    tok: &CancellationToken,
) -> Result<String, AppError> {
    let size = match &p.have {
        Some(s) => s.clone(),
        None => {
            let setting = app
                .state::<AppState>()
                .config
                .lock()
                .unwrap()
                .free_size
                .clone();
            let plan = free::plan_for(p.lib, &p.item, &setting).await?;
            let lock = free::queue_key(p.lib, &p.item.id, &plan.resolved_size);
            free::download_free(app, p.lib, &p.item, &plan, &p.root, info, &lock, tok).await?;
            plan.resolved_size
        }
    };
    // Hold the asset-size lock while copying, so a download of the same size can't rewrite
    // the files underneath.
    let lock = free::queue_key(p.lib, &p.item.id, &size);
    let state = app.state::<AppState>();
    let _guard = tokio::select! {
        _ = tok.cancelled() => return Err(AppError::Cancelled),
        g = state.asset_locks.lock(&lock) => g,
    };
    let src = size_folder(p, &size)?;
    let dst = dest_dir(&p.project, p.lib, &p.item.id);
    let engine = p.project.engine;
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
    let plan = tauri::async_runtime::spawn_blocking(move || plan_free_copy(&s, &d, engine))
        .await
        .map_err(|e| AppError::Other(e.to_string()))??;
    let tracker = Tracker::new(plan.total_bytes);
    emit(app, info, "copying", 0, plan.total_bytes, 0, None);
    let on_bytes = |n: u64| tracker.add(app, info, "copying", Advance::Transferred(n));
    let (_, unconverted) = copy_actions(&src, &dst, &plan, policy, tok, &on_bytes).await?;
    let mut msg = done_message(&p.project.name, engine, unconverted);
    if policy == ConflictPolicy::Skip && !plan.conflicts.is_empty() {
        msg += &format!(" Kept {} differing file(s).", plan.conflicts.len());
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{Engine, UeProject};
    use crate::sources::{LibraryId, folder::AssetState};
    use std::path::PathBuf;

    fn proj(engine: Engine) -> UeProject {
        UeProject {
            name: "G".into(),
            engine,
            path: "P".into(),
            dir: "P".into(),
            engine_version: None,
            last_opened: None,
        }
    }

    fn files(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn act(src: &str, dst: &str, flip: bool) -> Action {
        Action {
            src: src.into(),
            dst: dst.into(),
            flip,
        }
    }

    #[test]
    fn dest_dirs() {
        assert_eq!(
            dest_dir(
                &proj(Engine::Unreal),
                LibraryId::PolyHaven,
                "brick_wall_001"
            ),
            PathBuf::from("P").join("Content/AssetAtlas/PolyHaven/brick_wall_001")
        );
        assert_eq!(
            dest_dir(&proj(Engine::Unity), LibraryId::AmbientCg, "Bricks076"),
            PathBuf::from("P").join("Assets/AssetAtlas/ambientCG/Bricks076")
        );
        assert_eq!(
            dest_dir(&proj(Engine::Godot), LibraryId::PolyHaven, "brick_wall_001"),
            PathBuf::from("P").join("assetatlas/polyhaven/brick_wall_001")
        );
    }

    #[test]
    fn markers_never_copied() {
        let a = plan_actions(
            &files(&[".assetatlas.json", ".assetatlas-incomplete", "LICENSE.txt"]),
            Engine::Unreal,
        );
        assert_eq!(a, vec![act("LICENSE.txt", "LICENSE.txt", false)]);
    }

    #[test]
    fn ambientcg_keeps_matching_normal() {
        let f = files(&[
            "Bricks076_2K-PNG_Color.png",
            "Bricks076_2K-PNG_NormalDX.png",
            "Bricks076_2K-PNG_NormalGL.png",
        ]);
        assert_eq!(
            plan_actions(&f, Engine::Unreal),
            vec![
                act(
                    "Bricks076_2K-PNG_Color.png",
                    "Bricks076_2K-PNG_Color.png",
                    false
                ),
                act(
                    "Bricks076_2K-PNG_NormalDX.png",
                    "Bricks076_2K-PNG_NormalDX.png",
                    false
                ),
            ]
        );
        assert_eq!(
            plan_actions(&f, Engine::Unity),
            vec![
                act(
                    "Bricks076_2K-PNG_Color.png",
                    "Bricks076_2K-PNG_Color.png",
                    false
                ),
                act(
                    "Bricks076_2K-PNG_NormalGL.png",
                    "Bricks076_2K-PNG_NormalGL.png",
                    false
                ),
            ]
        );
    }

    #[test]
    fn polyhaven_material_flips_and_renames() {
        let f = files(&["brick_wall_001_nor_dx_2k.png"]);
        assert_eq!(
            plan_actions(&f, Engine::Godot),
            vec![act(
                "brick_wall_001_nor_dx_2k.png",
                "brick_wall_001_nor_gl_2k.png",
                true
            )]
        );
        assert_eq!(
            plan_actions(&f, Engine::Unreal),
            vec![act(
                "brick_wall_001_nor_dx_2k.png",
                "brick_wall_001_nor_dx_2k.png",
                false
            )]
        );
    }

    #[test]
    fn ambientcg_single_style_is_flipped_and_renamed() {
        let f = files(&["Rock_2K-PNG_NormalGL.png"]);
        assert_eq!(
            plan_actions(&f, Engine::Unreal),
            vec![act(
                "Rock_2K-PNG_NormalGL.png",
                "Rock_2K-PNG_NormalDX.png",
                true
            )]
        );
    }

    #[test]
    fn ambientcg_material_with_blend_file_still_renames() {
        let f = files(&["Rock_1K-PNG.blend", "Rock_1K-PNG_NormalGL.png"]);
        assert_eq!(
            plan_actions(&f, Engine::Unreal)[0],
            act("Rock_1K-PNG_NormalGL.png", "Rock_1K-PNG_NormalDX.png", true)
        );
    }

    #[test]
    fn jpg_material_normal_becomes_png() {
        assert_eq!(
            plan_actions(&files(&["x_nor_dx_2k.jpg"]), Engine::Unity),
            vec![act("x_nor_dx_2k.jpg", "x_nor_gl_2k.png", true)]
        );
    }

    #[test]
    fn model_textures_keep_names() {
        let f = files(&["Armchair_01.fbx", "textures/Armchair_01_nor_gl_2k.exr"]);
        assert_eq!(
            plan_actions(&f, Engine::Unreal),
            vec![
                act("Armchair_01.fbx", "Armchair_01.fbx", false),
                act(
                    "textures/Armchair_01_nor_gl_2k.exr",
                    "textures/Armchair_01_nor_gl_2k.exr",
                    true
                ),
            ]
        );
        assert_eq!(
            plan_actions(&f, Engine::Unity)[1],
            act(
                "textures/Armchair_01_nor_gl_2k.exr",
                "textures/Armchair_01_nor_gl_2k.exr",
                false
            )
        );
    }

    #[test]
    fn non_normal_files_untouched() {
        let f = files(&[
            "Bricks076.png",
            "Bricks076.usda",
            "Bricks076.mtlx",
            "LICENSE.txt",
        ]);
        let want: Vec<Action> = f.iter().map(|n| act(n, n, false)).collect();
        assert_eq!(plan_actions(&f, Engine::Unity), want);
        assert_eq!(style_of("Bricks076.png"), None);
        assert_eq!(style_of("x_NORMALdx.png"), Some(Style::Dx));
        assert_eq!(wanted(Engine::Unreal), Style::Dx);
        assert_eq!(wanted(Engine::Godot), Style::Gl);
    }

    fn st(complete: &[&str]) -> AssetState {
        AssetState {
            complete: complete.iter().map(|s| s.to_string()).collect(),
            incomplete: vec![],
        }
    }

    #[test]
    fn choose_size_rules() {
        assert_eq!(choose_size(Some(&st(&["4K"])), "2K"), Some("4K".into()));
        assert_eq!(
            choose_size(Some(&st(&["1K", "4K"])), "2K"),
            Some("1K".into())
        );
        assert_eq!(
            choose_size(Some(&st(&["1K", "3K"])), "2K"),
            Some("3K".into())
        );
        assert_eq!(
            choose_size(Some(&st(&["2K", "4K"])), "2K"),
            Some("2K".into())
        );
        assert_eq!(choose_size(Some(&st(&[])), "2K"), None);
        assert_eq!(choose_size(None, "2K"), None);
    }

    fn png(path: &std::path::Path, rgb: [u8; 3]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::ImageBuffer::from_pixel(2, 2, image::Rgb(rgb))
            .save(path)
            .unwrap();
    }

    #[test]
    fn plan_free_copy_conflicts_and_identical() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        for (n, c) in [("same.txt", "a"), ("diff.txt", "b"), ("new.txt", "c")] {
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join(n), c).unwrap();
        }
        std::fs::write(src.join(crate::sources::folder::DONE), "{}").unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("same.txt"), "a").unwrap();
        std::fs::write(dst.join("diff.txt"), "B!").unwrap();
        let plan = plan_free_copy(&src, &dst, Engine::Unreal).unwrap();
        assert_eq!(plan.identical, 1);
        assert_eq!(plan.conflicts, vec!["diff.txt".to_string()]);
        let dsts: Vec<_> = plan.actions.iter().map(|a| a.dst.as_str()).collect();
        assert_eq!(dsts, vec!["diff.txt", "new.txt"]);
        assert_eq!(plan.total_bytes, 2);
    }

    #[tokio::test]
    async fn readd_is_identical_including_flipped() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        png(&src.join("w_nor_dx_1k.png"), [10, 20, 30]);
        std::fs::write(src.join("LICENSE.txt"), "CC0").unwrap();
        let plan = plan_free_copy(&src, &dst, Engine::Unity).unwrap();
        assert_eq!(plan.actions.len(), 2);
        let tok = tokio_util::sync::CancellationToken::new();
        let out = copy_actions(&src, &dst, &plan, ConflictPolicy::Skip, &tok, &|_| {})
            .await
            .unwrap();
        assert_eq!(out, (2, 0));
        let flipped = image::open(dst.join("w_nor_gl_1k.png")).unwrap().to_rgb8();
        assert_eq!(flipped.get_pixel(0, 0), &image::Rgb([10, 235, 30]));
        assert!(!dst.join("w_nor_dx_1k.png").exists());
        let again = plan_free_copy(&src, &dst, Engine::Unity).unwrap();
        assert!(
            again.conflicts.is_empty() && again.actions.is_empty(),
            "{again:?}"
        );
        assert_eq!(again.identical, 2);
    }

    #[tokio::test]
    async fn skip_policy_keeps_existing() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("a.txt"), "new").unwrap();
        std::fs::write(dst.join("a.txt"), "mine").unwrap();
        let plan = plan_free_copy(&src, &dst, Engine::Godot).unwrap();
        let tok = tokio_util::sync::CancellationToken::new();
        let out = copy_actions(&src, &dst, &plan, ConflictPolicy::Skip, &tok, &|_| {})
            .await
            .unwrap();
        assert_eq!(out, (0, 0));
        assert_eq!(std::fs::read_to_string(dst.join("a.txt")).unwrap(), "mine");
        copy_actions(&src, &dst, &plan, ConflictPolicy::Overwrite, &tok, &|_| {})
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("a.txt")).unwrap(), "new");
    }

    #[tokio::test]
    async fn unconvertible_normal_is_copied_unchanged_and_counted() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("r_nor_dx_1k.tga"), "tga").unwrap();
        let plan = plan_free_copy(&src, &dst, Engine::Unity).unwrap();
        let tok = tokio_util::sync::CancellationToken::new();
        let out = copy_actions(&src, &dst, &plan, ConflictPolicy::Skip, &tok, &|_| {})
            .await
            .unwrap();
        assert_eq!(out, (1, 1));
        assert_eq!(
            std::fs::read_to_string(dst.join("r_nor_dx_1k.tga")).unwrap(),
            "tga"
        );
    }

    #[test]
    fn done_messages() {
        assert_eq!(
            done_message("MyGame", Engine::Unreal, 0),
            "Added to MyGame. Unreal will offer to import it: now if it's open, otherwise at its next start."
        );
        assert_eq!(
            done_message("G", Engine::Unity, 1),
            "Added to G. It's imported when you switch back to the editor. 1 normal map(s) couldn't be converted for Unity."
        );
        assert_eq!(
            done_message("G", Engine::Godot, 0),
            "Added to G. It's imported when you switch back to the editor."
        );
    }

    #[test]
    fn blend_files_left_out() {
        let f = files(&["Rock_1K-PNG.blend", "Rock_1K-PNG_Color.png"]);
        for e in [Engine::Unreal, Engine::Unity, Engine::Godot] {
            assert_eq!(
                plan_actions(&f, e),
                vec![act("Rock_1K-PNG_Color.png", "Rock_1K-PNG_Color.png", false)]
            );
        }
    }
}
