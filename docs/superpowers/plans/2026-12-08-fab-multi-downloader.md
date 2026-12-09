# Fab Multi-Downloader Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Windows desktop app that lists/searches the user's Fab library, marks titles present in the VaultCache, downloads many assets in parallel straight from Epic's CDN, and verifies/repairs downloads.

**Architecture:** Tauri v2 app. Rust backend (`src-tauri`) wraps `egs-api` 0.14 for Epic auth, Fab library and manifests; owns VaultCache detection, a tokio download engine and a verifier; exposes Tauri commands + `download-progress` events. Frontend is plain TypeScript + Vite (`src/`), no UI framework.

**Tech Stack:** Rust 1.100 stable (MSVC), Tauri 2, egs-api 0.14, tokio, reqwest (via egs-api), sha1, keyring 3, serde/serde_json, dirs, futures; Node 26 + Vite + TypeScript; `@tauri-apps/api` v2, `@tauri-apps/plugin-dialog`.

**Spec:** `docs/superpowers/specs/2026-12-08-fab-multi-downloader-design.md`

## Global Constraints

- Windows only. Rust edition 2024 (egs-api requires it).
- Never depend on the Epic launcher running; only read its settings files.
- Login URL: `https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode`
- Session persisted in Windows Credential Manager via `keyring`, service `fab-multi-downloader`, user `epic-session`, value = `serde_json` of `egs_api::api::types::account::UserData`.
- App data dir: `dirs::data_dir()/fab-multi-downloader/` holding `config.json`, `library.json` (cache), `index.json` (download index).
- Output layout: `<VaultCache>/<sanitized Title> UE_<ver>/<manifest filename>` (manifest filenames already start with `Content/`).
- Platform passed to `fab_asset_manifest`: `"Windows"`.
- Defaults: concurrent assets 3 (range 1–8), concurrent chunk requests 16, chunk retries 5 with backoff 1s·2^n, manifest 403 retries 3 with backoff 5s·2^n.
- A file is only given its final name after its SHA1 matches the manifest; in-progress files use suffix `.part`.
- Commits end with the Co-Authored-By / Claude-Session lines from the session.

## Review Focus

1. Titles containing Windows-illegal characters (`<>:"/\|?*`, trailing dots/spaces) → folder name sanitized; downloaded-detection still matches the launcher's folder for the same title. (Task 2 test `sanitize_and_match_illegal_chars`.)
2. Fab manifest request returns 403 (Cloudflare) → retried with backoff, then the asset fails with message "Fab refused the manifest request (403). Try again later." while other queued assets keep going. (Task 4 test `manifest_403_retries_then_errors`.)
3. A manifest whose chunk parts lack download links (egs-api's `files()` silently drops them) → asset fails with "Manifest incomplete: N chunk links missing"; no file written. (Task 4 test `missing_chunk_links_rejected`.)
4. App closed or download cancelled mid-file → only `.part` files remain; next download skips files whose size+SHA1 already match and replaces `.part` files. (Task 6 tests `resume_skips_good_files`, `cancel_leaves_only_part_files`.)
5. Title owned for several engine versions, launcher downloaded an older one → check mark shown; Verify uses the version parsed from the folder suffix, not the newest. (Task 2 test `detects_any_engine_version`, Task 5 test `verify_uses_folder_version`.)

---

### Task 1: Scaffold Tauri app and private GitHub repo

**Files:**
- Create: `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, `src/main.ts`, `src/styles.css`
- Create: `src-tauri/Cargo.toml`, `src-tauri/build.rs`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src-tauri/src/main.rs`, `src-tauri/src/lib.rs`
- Create: `.gitignore` (`node_modules`, `dist`, `src-tauri/target`), `README.md` (stub)

**Interfaces:**
- Produces: `lib.rs::run()`; `AppState` (Task 3 fills it); app identifier `com.renatofrlopes.fabmultidownloader`, product name `Fab Multi-Downloader`.

- [ ] **Step 1:** Scaffold with `npm create tauri-app@latest` template `vanilla-ts` into the repo root (or hand-write equivalent files), add Rust deps: `egs-api = "0.14"`, `tokio = { version = "1", features = ["full"] }`, `serde`, `serde_json`, `sha1 = "0.10"`, `hex`, `keyring = { version = "3", features = ["windows-native"] }`, `dirs = "6"`, `futures = "0.3"`, `thiserror = "2"`, `log`, `tauri-plugin-dialog = "2"`; dev-dep `tempfile = "3"`.
- [ ] **Step 2:** Run `npm install` then `cargo check --manifest-path src-tauri/Cargo.toml`. Expected: finishes without errors.
- [ ] **Step 3:** `git init`, commit everything (including spec + plan), then `gh repo create fab-multi-downloader --private --source . --push`. Expected: `gh repo view renatofrlopes/fab-multi-downloader --json visibility` → `"PRIVATE"`.

### Task 2: Config, VaultCache detection, folder naming and downloaded-scan

**Files:**
- Create: `src-tauri/src/config.rs`, `src-tauri/src/vault.rs`, `src-tauri/src/index.rs` (unit tests in-module)

**Interfaces:**
- Produces:
  - `struct Config { vault_override: Option<PathBuf>, max_concurrent_assets: u8 }` with `Config::load(dir:&Path)->Config` (default on missing/corrupt) and `save(&self, dir:&Path)->io::Result<()>`; `fn app_data_dir()->PathBuf`.
  - `fn detect_vault(local_appdata:&Path)->Option<PathBuf>` — order: eglv2 `com.epicgames.eglv2/fab/fab-settings.json` → `pluginOverrides.diskExport.customExportLocation`, else `downloadLocation`; then classic `EpicGamesLauncher/Saved/Config/Windows*/GameUserSettings.ini` key `VaultCacheLocation` (any section). Return only if non-empty.
  - `fn sanitize_title(title:&str)->String` — replace `<>:"/\|?*` and control chars with `_`, trim trailing dots/spaces.
  - `fn folder_name(title:&str, engine_version:&str)->String` → `"{sanitize_title} UE_{ver}"`, where `engine_version` like `"5.7"` (strip any leading `UE_`).
  - `fn normalize(s:&str)->String` — lowercase, keep only alphanumerics.
  - `struct LocalFolder { path: PathBuf, title_key: String, engine_version: String }`; `fn scan_vault(vault:&Path)->Vec<LocalFolder>` — subdirs matching `^(.*) UE_(\d+\.\d+)$`.
  - `fn match_local(title:&str, folders:&[LocalFolder])->Vec<&LocalFolder>` — by `normalize(title)==title_key`.
  - `index.rs`: `struct DownloadIndex(HashMap<String /*asset_id*/, IndexEntry{artifact_id, build_version, engine_version, folder}>)` with `load(dir)->DownloadIndex` / `save(dir)`.

- [ ] **Step 1: Write failing tests** in `vault.rs`:
  - `detects_eglv2_custom_export` — temp dir with fab-settings.json `{"downloadLocation":"D:\\A","pluginOverrides":{"diskExport":{"customExportLocation":"F:\\B"}}}` → `Some("F:\\B")`.
  - `falls_back_to_download_location` (customExportLocation null) → `Some("D:\\A")`.
  - `detects_classic_ini` — `GameUserSettings.ini` containing `VaultCacheLocation=E:\Vault` → `Some("E:\\Vault")`; nothing present → `None`.
  - `sanitize_and_match_illegal_chars` — `sanitize_title("Foo: Bar?.")=="Foo_ Bar_"`; `folder_name("Foo: Bar?","UE_5.7")=="Foo_ Bar_ UE_5.7"`; a folder `"Foo  Bar UE_5.7"` matches title `"Foo: Bar"`.
  - `detects_any_engine_version` — folders `"Junk Cars UE_5.6"`, `"Other UE_5.7"` → `match_local("Junk Cars", …)` returns one folder with `engine_version=="5.6"`.
  - `config_roundtrip_and_corrupt_default`.
- [ ] **Step 2:** `cargo test --manifest-path src-tauri/Cargo.toml vault config` → FAIL (not defined).
- [ ] **Step 3:** Implement the functions above.
- [ ] **Step 4:** Same command → PASS.
- [ ] **Step 5:** Commit `feat: VaultCache detection and local folder scan`.

### Task 3: Epic auth and session persistence

**Files:**
- Create: `src-tauri/src/auth.rs`, `src-tauri/src/state.rs`
- Modify: `src-tauri/src/lib.rs` (register commands, manage state)

**Interfaces:**
- Produces:
  - `struct AppState { egs: tokio::sync::Mutex<egs_api::EpicGames>, config: std::sync::Mutex<Config>, downloads: DownloadManager /* Task 6 */ }`
  - `fn extract_auth_code(body:&str)->Option<String>` — parses JSON `{"authorizationCode": "..."}` (also accepts a bare 32-hex code string, trimmed).
  - `trait SessionStore { fn load(&self)->Option<String>; fn save(&self, json:&str); fn clear(&self); }` with `KeyringStore`.
  - Tauri commands: `auth_status() -> Option<String>` (display name if logged in; restores session from store and calls `login()` to refresh; on failure clears store and returns None), `open_login_window()`, `submit_auth_code(code:String) -> Result<String,String>` (display name), `logout()`.
  - Login window: `WebviewWindowBuilder` label `epic-login` at the Global Constraints login URL, with an `initialization_script` that, when `location.pathname === "/id/api/redirect"`, reads `document.body.innerText`, extracts `authorizationCode`, and navigates to `https://fabmd.localhost/code?c=<code>`; `on_navigation` intercepts host `fabmd.localhost`, returns `false`, calls the same logic as `submit_auth_code`, emits event `auth-changed`, closes the window.

- [ ] **Step 1: Failing tests:** `extract_code_from_redirect_json` (`{"redirectUrl":"x","authorizationCode":"abc123","sid":null}` → `Some("abc123")`), `extract_code_rejects_null` (`authorizationCode:null` → None), `extract_code_bare_hex`; `session_roundtrip` using an in-memory `SessionStore` and `UserData` serde.
- [ ] **Step 2:** `cargo test … auth` → FAIL.
- [ ] **Step 3:** Implement; after successful auth, `save(serde_json::to_string(&egs.user_details()))`.
- [ ] **Step 4:** `cargo test … auth` → PASS; `cargo check` clean.
- [ ] **Step 5:** Commit `feat: Epic login with session persistence`.

### Task 4: Library and manifest fetching

**Files:**
- Create: `src-tauri/src/library.rs`, `src-tauri/src/manifest.rs`

**Interfaces:**
- Consumes: `AppState.egs`, `vault::{scan_vault, match_local}`, `config`.
- Produces:
  - DTO (serde, camelCase) `LibraryItem { asset_id, namespace, title, thumbnail: Option<String>, versions: Vec<AssetVersion>, downloaded: Vec<String> /* engine versions present locally */ }`, `AssetVersion { artifact_id, engine_versions: Vec<String> /* "5.7" form */ }`.
  - `fn to_library_items(lib:&FabLibrary, local:&[LocalFolder], index:&DownloadIndex)->Vec<LibraryItem>` sorted by title (case-insensitive); thumbnail = first image whose `type_field` contains "Thumbnail", else first image.
  - `fn newest_engine(item:&LibraryItem)->Option<(String /*artifact*/, String /*ver*/)>` — compare versions numerically.
  - Commands: `get_library(refresh: bool) -> Result<Vec<LibraryItem>,String>` (uses `library.json` cache unless `refresh`), `get_vault() -> Option<String>`, `set_vault(path:String)`.
  - `struct ManifestFile { path: String, sha1: String, size: u64, parts: Vec<ChunkRef> }`, `struct ChunkRef { guid: String, url: String, offset: u64, size: u64 }`, `struct AssetManifest { build_version: String, files: Vec<ManifestFile>, chunk_sha: HashMap<String,String> }`.
  - `trait ManifestApi { async fn asset_manifest(&self, artifact:&str, ns:&str, asset:&str)->Result<Vec<DownloadInfo>,EpicAPIError>; async fn download_manifest(&self, info:DownloadInfo, base:&str)->Result<DownloadManifest,EpicAPIError>; }` implemented for `EpicGames`.
  - `async fn fetch_manifest(api:&impl ManifestApi, artifact:&str, ns:&str, asset:&str)->Result<AssetManifest, AppError>` — retries `FabTimeout`/403 per Global Constraints; tries each `distribution_point_base_urls` entry in order; rejects if any file's `file_chunk_parts` count in `file_manifest_list` differs from `files()` result.
  - `enum AppError` (thiserror) with `ManifestBlocked`, `ManifestIncomplete(usize)`, `Network(String)`, `Io(String)`, `HashMismatch(String)`, `Cancelled`, `NotLoggedIn`; `Display` texts from Review Focus.

- [ ] **Step 1: Failing tests:** `maps_library_and_marks_downloaded` (FabAsset with project versions `["UE_5.6","UE_5.7"]` + local folder 5.6 → `downloaded==["5.6"]`, `engine_versions==["5.6","5.7"]`), `newest_engine_numeric` ("5.10" > "5.9"), `manifest_403_retries_then_errors` (fake ManifestApi returning `FabTimeout` always → `AppError::ManifestBlocked` after 4 calls; use `tokio::time::pause`), `missing_chunk_links_rejected`, `falls_back_to_second_distribution_point`.
- [ ] **Step 2:** `cargo test … library manifest` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat: Fab library listing and manifest fetch with retries`.

### Task 5: Verification

**Files:**
- Create: `src-tauri/src/verify.rs`

**Interfaces:**
- Consumes: `AssetManifest`, `vault::{match_local, folder_name}`, `library::LibraryItem`.
- Produces:
  - `enum FileStatus { Ok, Missing, SizeMismatch{expected:u64, actual:u64}, HashMismatch }`; `struct VerifyReport { folder: String, total: usize, ok: usize, bad: Vec<(String, FileStatus)> }` (serde).
  - `fn sha1_file(path:&Path)->io::Result<String>` (lowercase hex, 1 MiB buffer).
  - `fn verify_folder(root:&Path, files:&[ManifestFile], progress: impl Fn(usize,usize))->VerifyReport` — size check first, hash only if size matches.
  - `fn pick_version_for_folder(item:&LibraryItem, engine_version:&str)->Option<String /*artifact_id*/>`.
  - Command `verify_asset(asset_id:String, engine_version:String) -> Result<VerifyReport,String>` (spawned on blocking pool; emits `verify-progress {assetId, done, total}`).

- [ ] **Step 1: Failing tests:** `verify_all_ok`, `verify_reports_missing_size_and_hash` (three files, one deleted, one truncated, one byte-flipped), `verify_uses_folder_version` (item with artifacts A→["5.6"], B→["5.7"]; `pick_version_for_folder(item,"5.6")==Some("A")`).
- [ ] **Step 2:** `cargo test … verify` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat: manifest-based download verification`.

### Task 6: Download engine

**Files:**
- Create: `src-tauri/src/download.rs`

**Interfaces:**
- Consumes: `AssetManifest`, `ManifestFile`, `ChunkRef`, `verify::sha1_file`, `AppError`.
- Produces:
  - `trait ChunkSource: Send+Sync { async fn fetch(&self, url:&str)->Result<Vec<u8>,AppError>; }` with `HttpChunkSource` (reqwest client).
  - `async fn get_chunk(src:&dyn ChunkSource, r:&ChunkRef, expected_sha:Option<&str>)->Result<Vec<u8>,AppError>` — `Chunk::from_vec`, check SHA1 of `data` against `expected_sha` (from `chunk_sha`) or chunk header `sha_hash`; retries per Global Constraints.
  - `async fn download_file(src, root:&Path, f:&ManifestFile, chunk_sha:&HashMap<..>, sem:&Semaphore, cancel:&CancellationToken, on_bytes:impl Fn(u64))->Result<(),AppError>` — skip if existing size+SHA1 match; else prefetch parts with `futures::stream::iter(..).map(..).buffered(8)` (each acquiring `sem`), write `data[offset..offset+size]` sequentially to `<path>.part` while hashing, compare SHA1, rename.
  - `struct DownloadManager` — `enqueue(job: DownloadJob{asset_id, namespace, title, artifact_id, engine_version, only_files: Option<Vec<String>> /*repair*/})`, `cancel(asset_id)`, `set_max_assets(n)`; asset-level `Semaphore` (resizable via add_permits/forget), shared chunk `Semaphore(16)`; emits `download-progress { assetId, state: "queued"|"fetchingManifest"|"downloading"|"verifying"|"done"|"failed"|"cancelled", doneBytes, totalBytes, bytesPerSec, message }` at most every 250 ms per asset; on done writes index entry.
  - Commands `start_downloads(jobs: Vec<DownloadJob>)`, `cancel_download(asset_id)`, `set_parallel(n:u8)`, `repair_asset(asset_id, engine_version, files: Vec<String>)`.
  - Uses `tokio_util::sync::CancellationToken` (add `tokio-util` dep).

- [ ] **Step 1: Failing tests** with a fake `ChunkSource` serving chunks built in-test (uncompressed chunk v1 header: magic `0xB1FE3AA2` LE, version 1, header size, compressed size, 4×u32 guid, u64 hash, u8 0, then data):
  - `assembles_file_from_offsets` (file spanning two chunks with offsets) → content and SHA1 correct, no `.part` left.
  - `bad_chunk_retried_then_fails` (fake returns corrupt bytes) → `AppError::HashMismatch` after 6 attempts.
  - `resume_skips_good_files` (pre-written correct file → fake source receives 0 requests).
  - `cancel_leaves_only_part_files` (cancel token triggered mid-file → `Err(Cancelled)`, final path absent).
  - `respects_asset_concurrency` (max 2, 4 jobs with slow fake → never >2 in `downloading`).
- [ ] **Step 2:** `cargo test … download` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** → PASS; `cargo clippy -- -D warnings` clean.
- [ ] **Step 5:** Commit `feat: parallel chunk download engine with resume and cancel`.

### Task 7: User interface

**Files:**
- Modify: `index.html`, `src/main.ts`, `src/styles.css`
- Create: `src/api.ts` (typed `invoke`/`listen` wrappers for every command/event above)

**Interfaces:**
- Consumes: all commands and events from Tasks 3–6.

Screens (dark theme, dense table):
- **Login view** (when `auth_status()` is null): "Sign in with Epic" button → `open_login_window`; collapsible "Paste authorization code" input → `submit_auth_code`; link text explaining the code page.
- **Main view:** header with VaultCache path + [Change] (dialog folder picker → `set_vault`), user name + Logout, [Refresh library]. Toolbar: search input (client-side, `normalize`-style match on title, debounce 100 ms), filter chips All / Downloaded / Missing, count label "N titles". Table columns: select checkbox, ✔ (if `downloaded` non-empty, tooltip lists versions), thumbnail (lazy `loading="lazy"`), Title, UE version `<select>` (defaults to downloaded version if any, else newest), [Download] or [Verify] per row. Footer: [Download selected (n)], Parallel `<select>` 1–8 → `set_parallel`. Queue panel listing active jobs with progress bar, speed, state text, Cancel; failed jobs show message + Retry. Verify result dialog: "All N files OK" or list of bad files + [Repair] → `repair_asset`.
- Large libraries: render rows in chunks of 200 with "Show more" (no virtual-scroll library).

- [ ] **Step 1:** Implement `api.ts` and the views.
- [ ] **Step 2:** `npm run build` → no TypeScript errors.
- [ ] **Step 3:** `npm run tauri dev`; check with mock-free real backend: login view appears; after login, library loads, search filters, vault path matches the launcher's configured VaultCache, the three existing Vehicles VOL titles show ✔.
- [ ] **Step 4:** Commit `feat: library, queue and verify UI`.

### Task 8: End-to-end check and README

**Files:**
- Modify: `README.md`

- [ ] **Step 1:** Manual E2E on the real account: verify one existing VaultCache title (expect report; launcher-made folders may differ only if the launcher used a different build), download two small missing titles at once with Parallel=2, confirm both get ✔ and Verify reports all OK; cancel a third mid-way and restart it to confirm resume.
- [ ] **Step 2:** README: what it does, build (`npm install`, `npm run tauri build`), where data lives, the unofficial-API / ToS caveat, troubleshooting the 403 message.
- [ ] **Step 3:** `npm run tauri build` → installer under `src-tauri/target/release/bundle/`.
- [ ] **Step 4:** Commit `docs: README and release build`, `git push`.
