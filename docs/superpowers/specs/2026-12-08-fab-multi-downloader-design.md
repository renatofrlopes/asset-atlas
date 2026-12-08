# Fab Multi-Downloader — Design

Date: 2026-12-08 · Status: approved

## Intent
A desktop app (Windows) like "Fab downloader" but better: browse and search the whole Fab
library, see what is already in the VaultCache, download many assets at once, and verify
downloads — without depending on the Epic Games Launcher, which we don't control.

## Goals
- Search library by title; list all titles in the Fab library.
- Detect the configured VaultCache (from the Epic launcher install, else ask the user).
- Check mark on titles already downloaded.
- Multi-download (parallel assets + parallel chunks).
- "Verify" button per title: confirm a download is complete and uncorrupted (and repair).

## Non-goals (for now)
Launcher-API download mode, macOS/Linux, engine downloads, non-VaultCache content.

## Anti-goals
- Depending on the Epic launcher being installed/running for core features.
- Silently writing partial/corrupt files that look "downloaded".

## Approaches considered
1. **App downloads itself (chosen)** — Epic login in-app, Fab library + manifests via
   unofficial APIs, chunked CDN download. Independent of the launcher; risk: unofficial
   APIs, Cloudflare 403 on `/e/artifacts/{id}/manifest`.
2. Drive the eglv2 launcher's local API — simpler auth, but undocumented and capped by the
   launcher's own concurrency. Deferred as possible fallback.
Stack options were Python/PySide6, C#/.NET, Electron; user chose **Rust**.

## Decisions
- **Stack:** Tauri v2, Rust backend, `egs-api` 0.14 (MIT) for auth/library/manifest/chunk
  parsing, `tokio` for concurrency. UI: plain HTML + TypeScript via Vite.
- **Login:** in-app webview to
  `https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode`;
  capture `authorizationCode` from the redirect JSON automatically; manual paste fallback.
  Session (`UserData`) persisted in Windows Credential Manager (`keyring`).
- **VaultCache detection:** `%LOCALAPPDATA%\com.epicgames.eglv2\fab\fab-settings.json`
  (`pluginOverrides.diskExport.customExportLocation`, else `downloadLocation`) →
  classic `%LOCALAPPDATA%\EpicGamesLauncher\Saved\Config\Windows*\GameUserSettings.ini`
  (`[Launcher] DefaultAppInstallLocation`→ `VaultCacheLocation` key if present) → folder picker.
  User override persisted in app config.
- **Downloaded detection:** folder `<Title> UE_<ver>` in VaultCache (covers launcher
  downloads; title matching normalized for whitespace/punctuation) + app's own index
  (asset id, artifact id, build version, manifest hash) in app data dir.
- **Download engine:** N concurrent assets (default 3, user-configurable), shared pool of
  ~16 concurrent chunk requests; chunk hash checked, retried up to 5x with backoff; files
  assembled per manifest and SHA1-verified; output `<Title> UE_<ver>\Content\...`;
  already-correct files skipped (resume). Manifest 403s retried with backoff and surfaced
  clearly. Signed manifest URLs re-requested if expired. Platform defaults to "Windows".
- **Verify:** fetch manifest, check existence + size + SHA1 per file, report
  missing/corrupt, offer Repair (re-download only bad files).

## Left to the builder
UI styling details, exact module boundaries, caching of the library list, progress event
shapes.
