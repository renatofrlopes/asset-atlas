//! VaultCache detection, folder naming and scanning of already-downloaded assets.
use crate::platform::EpicRoots;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct LocalFolder {
    pub path: PathBuf,
    pub title_key: String,
    pub engine_version: String,
    pub incomplete: bool,
}

/// Present in an asset folder while a download/repair is unfinished.
pub const INCOMPLETE_MARKER: &str = ".fabmd-incomplete";

/// The launcher's VaultCache: new launcher settings, then classic launcher ini,
/// then the launcher's default folder if it exists.
pub fn detect_vault(roots: &EpicRoots) -> Option<PathBuf> {
    roots
        .eglv2
        .as_deref()
        .and_then(eglv2_vault)
        .or_else(|| classic_vault(&roots.settings, roots.launcher_cfg_prefix))
        .or_else(|| roots.default_vault.clone().filter(|d| d.is_dir()))
}

fn non_empty(s: Option<&str>) -> Option<PathBuf> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn eglv2_vault(eglv2: &Path) -> Option<PathBuf> {
    let p = eglv2.join("fab/fab-settings.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    non_empty(
        v.pointer("/pluginOverrides/diskExport/customExportLocation")
            .and_then(|x| x.as_str()),
    )
    .or_else(|| non_empty(v.get("downloadLocation").and_then(|x| x.as_str())))
}

fn classic_vault(settings: &Path, cfg_prefix: &str) -> Option<PathBuf> {
    let cfg = settings.join("EpicGamesLauncher/Saved/Config");
    let mut dirs: Vec<_> = std::fs::read_dir(cfg)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(cfg_prefix))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for d in dirs {
        let Ok(text) = std::fs::read_to_string(d.join("GameUserSettings.ini")) else {
            continue;
        };
        for line in text.lines() {
            if let Some((k, val)) = line.split_once('=')
                && k.trim().eq_ignore_ascii_case("VaultCacheLocation")
                && let Some(p) = non_empty(Some(val))
            {
                return Some(p);
            }
        }
    }
    None
}

pub fn sanitize_title(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    s.trim_end_matches(['.', ' ']).to_string()
}

pub fn folder_name(title: &str, engine_version: &str) -> String {
    let ver = engine_version.strip_prefix("UE_").unwrap_or(engine_version);
    format!("{} UE_{}", sanitize_title(title), ver)
}

pub fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Splits "Title UE_5.7" into ("Title", "5.7").
fn split_folder(name: &str) -> Option<(&str, &str)> {
    let (title, ver) = name.rsplit_once(" UE_")?;
    let (maj, min) = ver.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (digits(maj) && digits(min) && !title.trim().is_empty()).then_some((title, ver))
}

pub fn scan_vault(vault: &Path) -> Vec<LocalFolder> {
    let Ok(rd) = std::fs::read_dir(vault) else {
        return vec![];
    };
    rd.flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let (title, ver) = split_folder(&name)?;
            Some(LocalFolder {
                path: e.path(),
                title_key: normalize(title),
                engine_version: ver.to_string(),
                incomplete: e.path().join(INCOMPLETE_MARKER).exists(),
            })
        })
        .collect()
}

pub fn match_local<'a>(title: &str, folders: &'a [LocalFolder]) -> Vec<&'a LocalFolder> {
    let key = normalize(title);
    folders.iter().filter(|f| f.title_key == key).collect()
}

/// Where an asset's files live (or should go) for one engine version:
/// 1. a folder named exactly like the launcher would name it,
/// 2. the folder this app recorded for the asset,
/// 3. a punctuation/case-insensitive match — only if no other library title shares that key,
/// 4. otherwise a new exactly-named folder.
pub fn resolve_folder(
    vault: &Path,
    folders: &[LocalFolder],
    title: &str,
    engine_version: &str,
    index_folder: Option<&str>,
    key_shared: bool,
    os: crate::platform::Os,
) -> PathBuf {
    let exact = folder_name(title, engine_version);
    // Exact name first (case-sensitive file systems can hold both), then ignoring case —
    // except where another title differs only by case and the file system tells them apart.
    let ignore_case = !key_shared || os == crate::platform::Os::Windows;
    let named = |name: &str| {
        let file = |f: &&LocalFolder| f.path.file_name().map(|n| n.to_string_lossy().into_owned());
        folders
            .iter()
            .find(|f| file(f).is_some_and(|n| n == name))
            .or_else(|| {
                folders
                    .iter()
                    .find(|f| ignore_case && file(f).is_some_and(|n| n.eq_ignore_ascii_case(name)))
            })
    };
    if let Some(f) = named(&exact) {
        return f.path.clone();
    }
    if let Some(f) = index_folder
        .and_then(named)
        .filter(|f| f.engine_version == engine_version)
    {
        return f.path.clone();
    }
    if !key_shared
        && let Some(f) = match_local(title, folders)
            .into_iter()
            .find(|f| f.engine_version == engine_version)
    {
        return f.path.clone();
    }
    vault.join(exact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Os;
    use std::fs;

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    fn win(d: &Path) -> EpicRoots {
        EpicRoots::for_os(Os::Windows, d, Some(d)).unwrap()
    }

    /// Mac layout rooted in a temp dir (settings = `d`, default vault = `d/Shared`).
    fn mac(d: &Path) -> EpicRoots {
        EpicRoots {
            settings: d.to_path_buf(),
            eglv2: Some(d.join("com.epicgames.eglv2")),
            default_vault: Some(d.join("Shared")),
            ..EpicRoots::for_os(Os::Mac, d, None).unwrap()
        }
    }

    #[test]
    fn detects_classic_vault_with_mac_roots() {
        let d = tempfile::tempdir().unwrap();
        write(
            &d.path()
                .join("EpicGamesLauncher/Saved/Config/Mac/GameUserSettings.ini"),
            "[Launcher]\nVaultCacheLocation=/Vault\n",
        );
        assert_eq!(detect_vault(&mac(d.path())), Some(PathBuf::from("/Vault")));
    }

    #[test]
    fn default_vault_used_only_if_it_exists() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(detect_vault(&mac(d.path())), None);
        fs::create_dir_all(d.path().join("Shared")).unwrap();
        assert_eq!(detect_vault(&mac(d.path())), Some(d.path().join("Shared")));
    }

    #[test]
    fn mac_roots_missing_files_detect_nothing() {
        let d = tempfile::tempdir().unwrap();
        let mut r = mac(d.path());
        r.default_vault = None;
        // a Windows launcher config must not be picked up on a Mac
        write(
            &d.path()
                .join("EpicGamesLauncher/Saved/Config/Windows/GameUserSettings.ini"),
            "VaultCacheLocation=E:\\Vault\n",
        );
        assert_eq!(detect_vault(&r), None);
    }

    #[test]
    fn detects_eglv2_custom_export() {
        let d = tempfile::tempdir().unwrap();
        write(
            &d.path().join("com.epicgames.eglv2/fab/fab-settings.json"),
            r#"{"downloadLocation":"D:\\A","pluginOverrides":{"diskExport":{"customExportLocation":"F:\\B"}}}"#,
        );
        assert_eq!(detect_vault(&win(d.path())), Some(PathBuf::from("F:\\B")));
    }

    #[test]
    fn falls_back_to_download_location() {
        let d = tempfile::tempdir().unwrap();
        write(
            &d.path().join("com.epicgames.eglv2/fab/fab-settings.json"),
            r#"{"downloadLocation":"D:\\A","pluginOverrides":{"diskExport":{"customExportLocation":null}}}"#,
        );
        assert_eq!(detect_vault(&win(d.path())), Some(PathBuf::from("D:\\A")));
    }

    #[test]
    fn detects_classic_ini() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(detect_vault(&win(d.path())), None);
        write(
            &d.path()
                .join("EpicGamesLauncher/Saved/Config/Windows/GameUserSettings.ini"),
            "[Launcher]\r\nDefaultAppInstallLocation=C:\\X\r\nVaultCacheLocation=E:\\Vault\r\n",
        );
        assert_eq!(
            detect_vault(&win(d.path())),
            Some(PathBuf::from("E:\\Vault"))
        );
    }

    #[test]
    fn sanitize_and_match_illegal_chars() {
        assert_eq!(sanitize_title("Foo: Bar?."), "Foo_ Bar_");
        assert_eq!(folder_name("Foo: Bar?", "UE_5.7"), "Foo_ Bar_ UE_5.7");
        assert_eq!(folder_name("Foo", "5.7"), "Foo UE_5.7");
        let folders = vec![LocalFolder {
            path: PathBuf::from("x"),
            title_key: normalize("Foo  Bar"),
            engine_version: "5.7".into(),
            incomplete: false,
        }];
        assert_eq!(match_local("Foo: Bar", &folders).len(), 1);
    }

    #[test]
    fn detects_any_engine_version() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("Junk Cars UE_5.6/Content")).unwrap();
        fs::create_dir_all(d.path().join("Other UE_5.7")).unwrap();
        fs::create_dir_all(d.path().join("NoVersionHere")).unwrap();
        fs::write(d.path().join("file UE_5.7"), "").unwrap();
        let folders = scan_vault(d.path());
        assert_eq!(folders.len(), 2);
        let m = match_local("Junk Cars", &folders);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].engine_version, "5.6");
        assert!(!m[0].incomplete);
    }

    #[test]
    fn resolve_folder_prefers_exact_then_index_then_unique_fuzzy() {
        let v = Path::new("V:/vault");
        let lf = |name: &str| {
            let (t, ver) = name.rsplit_once(" UE_").unwrap();
            LocalFolder {
                path: v.join(name),
                title_key: normalize(t),
                engine_version: ver.into(),
                incomplete: false,
            }
        };
        let folders = vec![lf("Sci-Fi Crates UE_5.7"), lf("Old Name UE_5.7")];
        // exact
        assert_eq!(
            resolve_folder(v, &folders, "Sci-Fi Crates", "5.7", None, true, Os::Windows),
            v.join("Sci-Fi Crates UE_5.7")
        );
        // a different title with the same key must NOT reuse the other's folder
        assert_eq!(
            resolve_folder(v, &folders, "SciFi Crates", "5.7", None, true, Os::Windows),
            v.join("SciFi Crates UE_5.7")
        );
        // unique fuzzy match is reused (launcher naming quirks)
        assert_eq!(
            resolve_folder(v, &folders, "SciFi Crates", "5.7", None, false, Os::Windows),
            v.join("Sci-Fi Crates UE_5.7")
        );
        // index wins over fuzzy
        assert_eq!(
            resolve_folder(
                v,
                &folders,
                "New Name",
                "5.7",
                Some("Old Name UE_5.7"),
                true,
                Os::Windows
            ),
            v.join("Old Name UE_5.7")
        );
        // version must match
        assert_eq!(
            resolve_folder(
                v,
                &folders,
                "Sci-Fi Crates",
                "5.8",
                None,
                false,
                Os::Windows
            ),
            v.join("Sci-Fi Crates UE_5.8")
        );
    }

    #[test]
    fn resolve_folder_prefers_exact_case() {
        let v = Path::new("V:/vault");
        let lf = |name: &str| LocalFolder {
            path: v.join(name),
            title_key: normalize(name.rsplit_once(" UE_").unwrap().0),
            engine_version: "5.7".into(),
            incomplete: false,
        };
        let folders = vec![lf("Pack UE_5.7"), lf("pack UE_5.7")];
        assert_eq!(
            resolve_folder(v, &folders, "pack", "5.7", None, true, Os::Windows),
            v.join("pack UE_5.7")
        );
        assert_eq!(
            resolve_folder(v, &folders, "Pack", "5.7", None, true, Os::Windows),
            v.join("Pack UE_5.7")
        );
    }

    #[test]
    fn case_variant_of_another_title_is_not_reused_on_linux() {
        let v = Path::new("/vault");
        let folders = vec![LocalFolder {
            path: v.join("Pack UE_5.7"),
            title_key: normalize("Pack"),
            engine_version: "5.7".into(),
            incomplete: false,
        }];
        // "pack" and "Pack" are two different library titles (key shared)
        assert_eq!(
            resolve_folder(v, &folders, "pack", "5.7", None, true, Os::Linux),
            v.join("pack UE_5.7")
        );
        // the only title with that key may still use a differently-cased folder
        assert_eq!(
            resolve_folder(v, &folders, "pack", "5.7", None, false, Os::Linux),
            v.join("Pack UE_5.7")
        );
        // Windows: one folder whatever the case
        assert_eq!(
            resolve_folder(v, &folders, "pack", "5.7", None, true, Os::Windows),
            v.join("Pack UE_5.7")
        );
    }

    #[test]
    fn detects_incomplete_marker() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("Half UE_5.7")).unwrap();
        fs::write(d.path().join("Half UE_5.7").join(INCOMPLETE_MARKER), "").unwrap();
        fs::create_dir_all(d.path().join("Whole UE_5.7")).unwrap();
        let folders = scan_vault(d.path());
        assert!(match_local("Half", &folders)[0].incomplete);
        assert!(!match_local("Whole", &folders)[0].incomplete);
    }
}
