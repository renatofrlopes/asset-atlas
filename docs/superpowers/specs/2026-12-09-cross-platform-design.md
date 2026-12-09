# macOS and Linux support — design

## Intent

Fab Multi-Downloader runs only on Windows. The user wants it to work on macOS and Linux too, with
installers for all three built automatically for each release. The core (Epic login, library,
downloads, verify, copy, UI) is already cross-platform; what is Windows-only is where the app looks
for Epic/Unreal files, how the login is stored, and how it is packaged and built.

## Goals

- The same features on Windows, macOS and Linux.
- Find the VaultCache and Unreal projects automatically where each OS keeps them; fall back to asking
  (existing **Change** / **Browse for .uproject…**) when they can't be found.
- Keep the sign-in in the OS keychain: Windows Credential Manager, macOS Keychain, Linux Secret Service.
- Installers for all three, built by GitHub Actions when a version tag is pushed, attached to a draft
  release. Tests run on all three for every push.

## Non-goals

- Apple Developer ID signing and notarization ($99/year). macOS builds are ad-hoc signed only.
- Flatpak/Snap, ARM Linux, Windows ARM.
- Reading Linux third-party launchers (Heroic, Legendary) configs.

## Anti-goals

- Any change in Windows behavior. The 60 existing tests keep passing, and Windows paths are unchanged.
- Anything identifying the user in the repo, commits or release binaries (the repo is public).
  CI builds run on GitHub machines, so their embedded paths are the runner's, not the user's.

## Approach

Considered:
1. **Per-OS "Epic roots" table** (chosen): one small module computes, per OS, where Epic/Unreal keep
   their settings; the existing detection code takes those roots instead of `%LOCALAPPDATA%`. Pure
   functions taking the OS as a parameter, so every OS's paths are unit-tested on any machine.
2. `#[cfg(target_os)]` branches inside each function: less code, but each OS's paths could only be
   tested on that OS.
3. Ask the user for everything on non-Windows: simplest, but a worse product on macOS where the
   launcher and paths are knowable.

## Decided

- **Unreal's user settings folder** (`FPlatformProcess::UserSettingsDir`):
  Windows `%LOCALAPPDATA%`; macOS `~/Library/Application Support/Epic`; Linux `~/.config/Epic`.
  Editor recent projects: `<settings>/UnrealEngine/<ver>/Saved/Config/<WindowsEditor|MacEditor|LinuxEditor>/EditorSettings.ini`.
- **Epic launcher (classic) config**: `<settings>/EpicGamesLauncher/Saved/Config/<Windows*|Mac*>/GameUserSettings.ini`.
  New launcher (eglv2) `fab-settings.json`: Windows `%LOCALAPPDATA%/com.epicgames.eglv2`, macOS
  candidate `~/Library/Application Support/com.epicgames.eglv2` (unverified). No launcher on Linux.
- **macOS default VaultCache**: `/Users/Shared/UnrealEngine/Launcher/VaultCache`, used only if it exists.
- The macOS paths above follow Unreal's documented layout but are **unverified on a real Mac**; wrong
  paths must degrade to "ask the user", never crash.
- **Keyring**: enable the keyring crate's macOS and Linux (Secret Service, pure-Rust crypto) backends.
  If saving the sign-in fails (e.g. no Secret Service on a minimal Linux), the session still works for
  this run and the app shows: "Couldn't save your sign-in to the system keychain, so you'll need to
  sign in again next time."
- **Paths in manifests**: backslashes are treated as folder separators on every OS.
- **Case**: on Windows, folder and project matching ignores case (as today); on macOS/Linux an exact
  match wins, and project de-duplication is case-sensitive on Linux.
- **Packaging**: NSIS (Windows), `.app` + `.dmg` (macOS, universal Intel+Apple Silicon, ad-hoc signed),
  AppImage + `.deb` (Linux).
- **CI**: `ci.yml` runs Rust tests and the UI build on Windows, macOS and Ubuntu for pushes and PRs;
  `release.yml` builds all installers on a `v*` tag with `tauri-action` and creates a draft release.
- README: supported platforms, per-OS install notes (macOS: Gatekeeper workaround; Linux:
  WebKitGTK and Secret Service), and the tag-based release process.

## Left to the builder

Exact module/function names, CI job layout, Linux apt package list, and README wording.
