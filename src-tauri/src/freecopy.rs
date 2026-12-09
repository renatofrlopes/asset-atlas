//! "Add to project" for free assets: where they go in an Unreal, Unity or Godot project, which
//! files are copied, and which normal maps are converted on the way.
use crate::projects::{Engine, UeProject};
use crate::sources::{LibraryId, folder};
use std::path::PathBuf;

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

const MODEL_EXTS: [&str; 5] = ["fbx", "gltf", "glb", "obj", "blend"];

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
        if name == folder::DONE || name == folder::INCOMPLETE {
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
}
