//! Discovering Unreal Engine projects on this machine.
use crate::platform::{EpicRoots, Os};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UeProject {
    pub name: String,
    /// Full path of the .uproject file.
    pub path: String,
    /// Project folder (contains Content).
    pub dir: String,
    pub engine_version: Option<String>,
    pub last_opened: Option<String>,
}

/// Parses `RecentlyOpenedProjectFiles=(ProjectName="…",LastOpenTime=…)` lines.
pub fn parse_recent(ini: &str) -> Vec<(PathBuf, String)> {
    ini.lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("RecentlyOpenedProjectFiles=")?;
            let after = rest.split_once("ProjectName=\"")?.1;
            let (path, tail) = after.split_once('"')?;
            let time = tail
                .split_once("LastOpenTime=")
                .map(|(_, t)| t.trim_end_matches(')').trim().to_string())
                .unwrap_or_default();
            (!path.is_empty()).then(|| (PathBuf::from(path), time))
        })
        .collect()
}

/// `EngineAssociation` when it is a plain version like "5.8".
pub fn uproject_version(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let ver = v.get("EngineAssociation")?.as_str()?.trim();
    let (maj, min) = ver.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (digits(maj) && digits(min)).then(|| ver.to_string())
}

/// Identity of a project path for de-duplication: Windows paths ignore case and slash style,
/// macOS paths ignore case (its default disk format does), Linux paths are compared exactly.
fn key(p: &Path, os: Os) -> String {
    match os {
        Os::Windows => p.display().to_string().replace('/', "\\").to_lowercase(),
        Os::Mac => p.display().to_string().to_lowercase(),
        Os::Linux => p.display().to_string(),
    }
}

/// The path as stored on disk (real casing, backslashes), without the `\\?\` prefix.
fn on_disk(path: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(path).ok()?;
    let s = c.display().to_string();
    Some(match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => c,
    })
}

fn project_at(path: &Path, last_opened: Option<String>) -> Option<UeProject> {
    if !path.is_file() {
        return None;
    }
    let path = &on_disk(path)?;
    let engine_version = std::fs::read_to_string(path)
        .ok()
        .and_then(|j| uproject_version(&j));
    Some(UeProject {
        name: path.file_stem()?.to_string_lossy().to_string(),
        path: path.display().to_string(),
        dir: path.parent()?.display().to_string(),
        engine_version,
        last_opened,
    })
}

/// Projects from every installed editor version's recent list, then `extra` (user-added).
pub fn discover(roots: &EpicRoots, extra: &[PathBuf]) -> Vec<UeProject> {
    use std::collections::HashMap;
    // key -> (path as first seen, newest LastOpenTime)
    let mut recent: HashMap<String, (PathBuf, String)> = HashMap::new();
    if let Ok(versions) = std::fs::read_dir(roots.settings.join("UnrealEngine")) {
        for v in versions.flatten() {
            let ini = v
                .path()
                .join("Saved/Config")
                .join(roots.editor_cfg)
                .join("EditorSettings.ini");
            let Ok(text) = std::fs::read_to_string(ini) else {
                continue;
            };
            for (path, time) in parse_recent(&text) {
                let e = recent
                    .entry(key(&path, roots.os))
                    .or_insert_with(|| (path.clone(), String::new()));
                if time > e.1 {
                    e.1 = time;
                }
            }
        }
    }
    // Merge by the resolved on-disk path: the same project can be spelled differently
    // (short names, `..`, symlinked folders, other case on macOS), keeping the newest time.
    let mut by_disk: HashMap<String, UeProject> = HashMap::new();
    for (path, time) in recent.into_values() {
        let Some(p) = project_at(&path, (!time.is_empty()).then_some(time)) else {
            continue;
        };
        let k = key(Path::new(&p.path), roots.os);
        match by_disk.get(&k) {
            Some(old) if old.last_opened >= p.last_opened => {}
            _ => {
                by_disk.insert(k, p);
            }
        }
    }
    let mut seen: std::collections::HashSet<String> = by_disk.keys().cloned().collect();
    let mut detected: Vec<UeProject> = by_disk.into_values().collect();
    detected.sort_by(|a, b| b.last_opened.cmp(&a.last_opened));
    let mut extras: Vec<UeProject> = extra
        .iter()
        .filter_map(|p| project_at(p, None))
        .filter(|p| seen.insert(key(Path::new(&p.path), roots.os)))
        .collect();
    extras.sort_by_key(|p| p.name.to_lowercase());
    detected.extend(extras);
    detected
}

// ───────────────────────── Tauri commands ─────────────────────────

use crate::state::AppState;
use tauri::State;

#[tauri::command(async)]
pub fn list_projects(state: State<'_, AppState>) -> Vec<UeProject> {
    let extra = state.config.lock().unwrap().extra_projects.clone();
    EpicRoots::current()
        .map(|r| discover(&r, &extra))
        .unwrap_or_default()
}

#[tauri::command(async)]
pub fn add_project(state: State<'_, AppState>, path: String) -> Result<UeProject, String> {
    let p = PathBuf::from(&path);
    if p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("uproject"))
        != Some(true)
    {
        return Err("Pick a .uproject file.".into());
    }
    let project = project_at(&p, None).ok_or("That .uproject file doesn't exist.")?;
    let mut cfg = state.config.lock().unwrap();
    if !cfg
        .extra_projects
        .iter()
        .any(|e| key(e, Os::current()) == key(&p, Os::current()))
    {
        cfg.extra_projects.push(p);
        cfg.save(&state.data_dir).map_err(|e| e.to_string())?;
    }
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_recent_lines() {
        let ini = "[/Script/UnrealEd.EditorSettings]\r\nCreatedProjectPaths=D:\\Projects\r\n\
RecentlyOpenedProjectFiles=(ProjectName=\"D:/My Projects/Alpha/Alpha.uproject\",LastOpenTime=2026.12.09-00.41.53)\r\n\
RecentlyOpenedProjectFiles=(ProjectName=\"D:/Projects/Beta/Beta.uproject\",LastOpenTime=2026.12.04-00.14.42)\r\n";
        let r = parse_recent(ini);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].0, PathBuf::from("D:/My Projects/Alpha/Alpha.uproject"));
        assert_eq!(r[0].1, "2026.12.09-00.41.53");
    }

    #[test]
    fn uproject_version_unknown_for_guid_or_garbage() {
        assert_eq!(
            uproject_version(r#"{"FileVersion":3,"EngineAssociation":"5.8"}"#),
            Some("5.8".into())
        );
        assert_eq!(
            uproject_version(r#"{"EngineAssociation":"{A1B2C3D4-0000-1111-2222-333344445555}"}"#),
            None
        );
        assert_eq!(uproject_version(r#"{"EngineAssociation":""}"#), None);
        assert_eq!(uproject_version("nope"), None);
    }

    fn make_project(root: &Path, rel: &str, ver: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, format!(r#"{{"EngineAssociation":"{ver}"}}"#)).unwrap();
        p
    }

    fn write_ini(appdata: &Path, ver: &str, entries: &[(&Path, &str)]) {
        write_editor_ini(appdata, "WindowsEditor", ver, entries)
    }

    fn write_editor_ini(settings: &Path, editor: &str, ver: &str, entries: &[(&Path, &str)]) {
        let dir = settings.join(format!("UnrealEngine/{ver}/Saved/Config/{editor}"));
        fs::create_dir_all(&dir).unwrap();
        let mut s = String::from("[/Script/UnrealEd.EditorSettings]\n");
        for (p, t) in entries {
            s += &format!(
                "RecentlyOpenedProjectFiles=(ProjectName=\"{}\",LastOpenTime={t})\n",
                p.display()
            );
        }
        fs::write(dir.join("EditorSettings.ini"), s).unwrap();
    }

    #[test]
    fn merges_dedupes_and_drops_missing() {
        let d = tempfile::tempdir().unwrap();
        let appdata = d.path().join("appdata");
        let old = make_project(d.path(), "Old/Old.uproject", "5.7");
        let new = make_project(d.path(), "New/New.uproject", "5.8");
        let extra = make_project(d.path(), "Extra/Extra.uproject", "{GUID}");
        let new_alt = PathBuf::from(new.display().to_string().to_uppercase().replace('\\', "/"));
        let missing = d.path().join("Gone/Gone.uproject");
        write_ini(
            &appdata,
            "5.7",
            &[
                (&old, "2026.01.01-10.00.00"),
                (&missing, "2026.12.01-10.00.00"),
            ],
        );
        // Windows/macOS file systems ignore case, so both spellings are the same project
        // (on Linux the upper-case one would be a different, missing file).
        let new_newest = if new_alt.exists() { &new_alt } else { &new };
        write_ini(
            &appdata,
            "5.8",
            &[
                (new_newest, "2026.12.09-00.41.53"),
                (&new, "2026.11.01-00.00.00"),
            ],
        );

        let roots = EpicRoots::for_os(Os::Windows, &appdata, Some(&appdata)).unwrap();
        let list = discover(&roots, &[extra.clone(), old.clone()]);
        let names: Vec<_> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["New", "Old", "Extra"]);
        assert_eq!(list[0].engine_version.as_deref(), Some("5.8"));
        assert_eq!(list[0].last_opened.as_deref(), Some("2026.12.09-00.41.53"));
        assert_eq!(list[2].engine_version, None);
        assert_eq!(list[2].last_opened, None);
        // reported as the real on-disk folder (temp dirs may be short names or symlinks)
        assert_eq!(
            PathBuf::from(&list[1].dir),
            on_disk(&old).unwrap().parent().unwrap()
        );
    }

    #[test]
    fn discovers_linux_editor_recent_projects() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let proj = make_project(d.path(), "Games/Alpha/Alpha.uproject", "5.8");
        let roots = EpicRoots::for_os(Os::Linux, &home, None).unwrap();
        write_editor_ini(
            &roots.settings,
            "LinuxEditor",
            "5.8",
            &[(&proj, "2026.12.01-10.00.00")],
        );
        // a Windows editor config must be ignored on Linux
        let other = make_project(d.path(), "Games/Beta/Beta.uproject", "5.8");
        write_editor_ini(
            &roots.settings,
            "WindowsEditor",
            "5.8",
            &[(&other, "2026.12.02-10.00.00")],
        );
        let names: Vec<_> = discover(&roots, &[]).into_iter().map(|p| p.name).collect();
        assert_eq!(names, vec!["Alpha"]);
    }

    #[test]
    fn project_key_is_case_sensitive_only_on_linux() {
        let (a, b) = (
            Path::new("/p/Game/Game.uproject"),
            Path::new("/p/game/game.uproject"),
        );
        assert_eq!(key(a, Os::Windows), key(b, Os::Windows));
        assert_ne!(key(a, Os::Linux), key(b, Os::Linux));
        // macOS disks ignore case by default
        assert_eq!(key(a, Os::Mac), key(b, Os::Mac));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn discover_keeps_case_distinct_projects_on_linux() {
        let d = tempfile::tempdir().unwrap();
        let a = make_project(d.path(), "p/Game/Game.uproject", "5.8");
        let b = make_project(d.path(), "p/game/game.uproject", "5.8");
        let roots = EpicRoots::for_os(Os::Linux, &d.path().join("home"), None).unwrap();
        write_editor_ini(
            &roots.settings,
            "LinuxEditor",
            "5.8",
            &[(&a, "2026.12.01-10.00.00"), (&b, "2026.12.02-10.00.00")],
        );
        assert_eq!(discover(&roots, &[]).len(), 2);
    }

    #[test]
    fn added_project_spelled_differently_is_not_duplicated() {
        let d = tempfile::tempdir().unwrap();
        let proj = make_project(d.path(), "Alpha/Alpha.uproject", "5.8");
        let roots = EpicRoots::for_os(
            Os::current(),
            &d.path().join("home"),
            Some(&d.path().join("la")),
        )
        .unwrap();
        write_editor_ini(
            &roots.settings,
            roots.editor_cfg,
            "5.8",
            &[(&proj, "2026.12.01-10.00.00")],
        );
        // same file, other spelling (as with short names or symlinked folders)
        let other = d
            .path()
            .join("Alpha")
            .join("..")
            .join("Alpha")
            .join("Alpha.uproject");
        assert_eq!(discover(&roots, &[other]).len(), 1);
    }

    #[test]
    fn recent_project_spelled_two_ways_is_listed_once_with_newest_time() {
        let d = tempfile::tempdir().unwrap();
        let proj = make_project(d.path(), "Alpha/Alpha.uproject", "5.8");
        let other = d
            .path()
            .join("Alpha")
            .join("..")
            .join("Alpha")
            .join("Alpha.uproject");
        let roots = EpicRoots::for_os(
            Os::current(),
            &d.path().join("home"),
            Some(&d.path().join("la")),
        )
        .unwrap();
        write_editor_ini(
            &roots.settings,
            roots.editor_cfg,
            "5.8",
            &[
                (&proj, "2026.01.01-10.00.00"),
                (&other, "2026.12.01-10.00.00"),
            ],
        );
        let list = discover(&roots, &[]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].last_opened.as_deref(), Some("2026.12.01-10.00.00"));
    }
}
