//! Where Epic and Unreal keep their per-user files on each OS.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// Per-OS roots for Epic launcher and Unreal Editor files.
#[derive(Debug, Clone, PartialEq)]
pub struct EpicRoots {
    pub os: Os,
    /// Unreal's user settings dir (`FPlatformProcess::UserSettingsDir`).
    pub settings: PathBuf,
    /// New Epic launcher data dir (holds `fab/fab-settings.json`).
    pub eglv2: Option<PathBuf>,
    /// Classic launcher config sub-folder prefix under `EpicGamesLauncher/Saved/Config`.
    pub launcher_cfg_prefix: &'static str,
    /// Editor config folder under `UnrealEngine/<ver>/Saved/Config`.
    pub editor_cfg: &'static str,
    /// Launcher default VaultCache, used only if it exists.
    pub default_vault: Option<PathBuf>,
}

impl EpicRoots {
    pub fn for_os(os: Os, home: &Path, local_appdata: Option<&Path>) -> Option<EpicRoots> {
        Some(match os {
            Os::Windows => {
                let la = local_appdata?;
                EpicRoots {
                    os,
                    settings: la.to_path_buf(),
                    eglv2: Some(la.join("com.epicgames.eglv2")),
                    launcher_cfg_prefix: "Windows",
                    editor_cfg: "WindowsEditor",
                    default_vault: None,
                }
            }
            Os::Mac => {
                let support = home.join("Library/Application Support");
                EpicRoots {
                    os,
                    settings: support.join("Epic"),
                    eglv2: Some(support.join("com.epicgames.eglv2")),
                    launcher_cfg_prefix: "Mac",
                    editor_cfg: "MacEditor",
                    default_vault: Some(PathBuf::from(
                        "/Users/Shared/UnrealEngine/Launcher/VaultCache",
                    )),
                }
            }
            Os::Linux => EpicRoots {
                os,
                settings: home.join(".config/Epic"),
                eglv2: None,
                launcher_cfg_prefix: "Linux",
                editor_cfg: "LinuxEditor",
                default_vault: None,
            },
        })
    }

    pub fn current() -> Option<EpicRoots> {
        let home = dirs::home_dir()?;
        EpicRoots::for_os(Os::current(), &home, dirs::data_local_dir().as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_for_each_os() {
        let w = EpicRoots::for_os(
            Os::Windows,
            Path::new("C:/Users/u"),
            Some(Path::new("C:/L")),
        )
        .unwrap();
        assert_eq!(w.settings, PathBuf::from("C:/L"));
        assert_eq!(w.eglv2, Some(PathBuf::from("C:/L/com.epicgames.eglv2")));
        assert_eq!(
            (w.launcher_cfg_prefix, w.editor_cfg),
            ("Windows", "WindowsEditor")
        );
        assert_eq!(w.default_vault, None);
        assert_eq!(
            EpicRoots::for_os(Os::Windows, Path::new("C:/Users/u"), None),
            None
        );

        let m = EpicRoots::for_os(Os::Mac, Path::new("/Users/u"), None).unwrap();
        assert_eq!(
            m.settings,
            PathBuf::from("/Users/u/Library/Application Support/Epic")
        );
        assert_eq!(
            m.eglv2,
            Some(PathBuf::from(
                "/Users/u/Library/Application Support/com.epicgames.eglv2"
            ))
        );
        assert_eq!((m.launcher_cfg_prefix, m.editor_cfg), ("Mac", "MacEditor"));
        assert_eq!(
            m.default_vault,
            Some(PathBuf::from(
                "/Users/Shared/UnrealEngine/Launcher/VaultCache"
            ))
        );

        let l = EpicRoots::for_os(Os::Linux, Path::new("/home/u"), None).unwrap();
        assert_eq!(l.settings, PathBuf::from("/home/u/.config/Epic"));
        assert_eq!(l.eglv2, None);
        assert_eq!(
            (l.launcher_cfg_prefix, l.editor_cfg),
            ("Linux", "LinuxEditor")
        );
        assert_eq!(l.default_vault, None);
    }
}
