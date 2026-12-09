# Free Libraries (Poly Haven, ambientCG) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Poly Haven and ambientCG tabs next to Fab. Each lists its whole catalog, cached locally, with search, filters and license info. Assets download through the existing queue into a free-library folder, with ✔/◐ marks, resume, and a LICENSE.txt.

**Architecture:**
- A new Rust module tree `src-tauri/src/sources/`.
  - Pure parsers per library: catalog → shared `CatalogItem`; files/downloads → `DownloadPlan`.
  - A catalog cache, a library-folder module (layout, markers, scan, license files), and a plain-HTTP file downloader with resume, md5 and safe unzip.
  - Tauri commands.
- Free downloads run on the existing `DownloadManager`, and they report through the existing `download-progress` event with `kind: "free"`.
- The UI becomes a shell: tab bar, update bar, the active tab's view, and the always-visible queue.
  - The Fab view is today's screen, rendered into the view host.
  - The free tabs live in a new `src/free.ts`.

**Tech Stack:** Rust (tokio, reqwest 0.12, serde_json, new crates `md-5` and `zip`), Tauri v2, TypeScript (vanilla).

**Spec:** `docs/superpowers/specs/2026-12-09-free-libraries-design.md`

## Global Constraints

- **User-Agent** on every request to the libraries: `AssetAtlas/<version> (+https://github.com/renatofrlopes/asset-atlas)`. Use `env!("CARGO_PKG_VERSION")`. If the repo rename was held back, use the old repo URL.
- **Poly Haven credit:** a visible "Powered by Poly Haven" with a link to https://polyhaven.com on the Poly Haven tab. It must not imply endorsement.
- **Endpoints:**
  - Poly Haven: `https://api.polyhaven.com/assets?type=hdris|textures|models` and `https://api.polyhaven.com/files/{id}`.
  - ambientCG v3: `https://ambientcg.com/api/v3/assets?limit=500&include=title,tags,type,thumbnails,url&offset=…`. Follow `nextPageHttp`. Per-asset downloads: `…/assets?id={id}&include=downloads`.
  - Download URLs are used exactly as the APIs give them.
- **Catalog cache:**
  - Path: `<app data>/catalogs/<library>.json`.
  - Refresh when the cache is older than 24 hours, or on the Refresh button.
  - If the network fails, keep the cache and show a quiet "Couldn't refresh" note.
- **Library folder:** `config.freeLibrary`. Layout `<root>/<Library>/<asset-id>/<size>/`, where `<Library>` is `PolyHaven` or `ambientCG`.
  - `.assetatlas.json` is written last.
  - `.assetatlas-incomplete` is present during a download, along with the `*.part` files.
  - Every size folder gets a `LICENSE.txt`.
- **Sizes:** `1K | 2K | 4K | 8K`. Default `2K`, remembered in `config.freeSize`.
- **Poly Haven files:**
  - Texture maps `Diffuse, nor_dx, Rough, AO, Displacement`, plus `Metal` and `arm` if present, as PNG (JPG if a map has no PNG).
  - Models: `fbx` and its `include` files.
  - HDRIs: `hdri` … `hdr`.
  - Every file is checked against its md5.
- **ambientCG files:**
  - Materials: the `<size>-PNG` zip.
  - HDRIs: the `<size>` zip.
  - Models: `SQ-<size>-PNG`, or the closest available.
  - Other types: the best match by the rule in Task 2.
  - Zips are extracted, then deleted, and paths that escape the folder are rejected.
- **License filter:** the default "Commercial use" shows CC0 and CC BY. SA, ND, NC and Editorial are hidden by default.
- **Marks:** a row shows ✔ if any size is complete (badge "✔ 2K, 4K"), and ◐ if one is unfinished and none is complete. The queue key is `<library>:<id>:<resolved size>`.
- **Sign-in:** the free tabs work without an Epic sign-in. The app opens on the last tab used (`config.lastTab`).
- **The Fab tab's behavior is unchanged.**
- **Commits:** as in the rename plan (author `renatofrlopes`, Co-Authored-By only).

## Deviation from the spec (planner's ruling)

- **Thumbnails:** the spec says "two at a time, as Fab sizes do today". The plan uses the browser's native
  `loading="lazy"` with the 200-row pages instead. Only rows near the screen load, the CDNs (Poly Haven,
  ambientCG) handle that load, and no custom queue is needed. Cost if wrong: a burst of thumbnail requests
  when scrolling fast.

## Review Focus

1. **Interrupted downloads** (app closed or cancelled mid-file). Retrying resumes from the `.part` file, or restarts it cleanly if the server ignores `Range`. The size never shows ✔ until `.assetatlas.json` is written. Pinned in Task 4.
2. **ambientCG zip entries with `..` or absolute paths.** They are rejected, and the size fails with a clear message instead of writing outside the folder. Pinned in Task 4.
3. **No network on launch while a cache exists.** The tab shows the cached catalog and a quiet note; no error screen. Pinned in Task 3.
4. **Picked size larger than the asset offers.** For example, 8K picked and the asset tops out at 4K. The download resolves to 4K, and if 4K is complete nothing is queued. Pinned in Tasks 2 and 5.
5. **Poly Haven file whose md5 doesn't match after download.** The file is deleted and retried. After the retries, the size fails and stays ◐, not ✔. Pinned in Task 4.

---

### Task 1: Shared types, licenses, sizes

**Files:**
- Create: `src-tauri/src/sources/mod.rs`
- Modify: `src-tauri/src/lib.rs` (`pub mod sources;`)
- Modify: `src-tauri/src/config.rs` (fields `free_library: Option<PathBuf>`, `free_size: String` default `"2K"`, `last_tab: String` default `"fab"`; extend the roundtrip test)

**Interfaces:**
- Produces, in `sources/mod.rs`:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryId { PolyHaven, AmbientCg }
impl LibraryId {
    pub fn folder(self) -> &'static str;   // "PolyHaven" | "ambientCG"
    pub fn key(self) -> &'static str;      // "polyhaven" | "ambientcg"  (cache file / queue key prefix)
    pub fn parse(s: &str) -> Option<LibraryId>; // accepts key()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind { Material, Hdri, Model, Decal, Other }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct License { pub slug: String, pub label: String, pub url: String, pub commercial: bool, pub attribution: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub source: LibraryId, pub id: String, pub title: String, pub kind: Kind,
    pub categories: Vec<String>, pub tags: Vec<String>, pub thumbnail: Option<String>,
    pub page_url: String, pub author: Option<String>, pub license: License, pub sizes: Vec<String>,
}
pub struct PlannedFile { pub url: String, pub rel_path: String, pub size: Option<u64>, pub md5: Option<String>, pub unzip: bool }
pub struct DownloadPlan { pub resolved_size: String, pub files: Vec<PlannedFile> }
pub const SIZES: [&str; 4] = ["1K", "2K", "4K", "8K"];
pub fn license_from_slug(slug: &str) -> License;
pub fn resolve_size(available: &[String], picked: &str) -> Option<String>;
pub fn user_agent() -> String;
```

- [ ] **Step 1: Write failing tests** in `sources/mod.rs`:

```rust
#[test] fn licenses_map_commercial_and_attribution() {
    let l = license_from_slug("cc0"); assert!(l.commercial && !l.attribution);
    let l = license_from_slug("by"); assert!(l.commercial && l.attribution);
    for s in ["by-sa", "by-nd"] { let l = license_from_slug(s); assert!(l.commercial && l.attribution); }
    for s in ["by-nc", "by-nc-sa", "by-nc-nd", "ed"] { assert!(!license_from_slug(s).commercial); }
    assert!(!license_from_slug("something-new").commercial); // unknown = not commercial
}
#[test] fn resolve_size_exact_then_largest_below_then_smallest() {
    let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(resolve_size(&v(&["1K","2K","4K"]), "2K").as_deref(), Some("2K"));
    assert_eq!(resolve_size(&v(&["1K","2K","4K"]), "8K").as_deref(), Some("4K"));
    assert_eq!(resolve_size(&v(&["4K","8K"]), "1K").as_deref(), Some("4K"));
    assert_eq!(resolve_size(&v(&[]), "2K"), None);
}
#[test] fn user_agent_names_app_and_repo() {
    assert!(user_agent().starts_with(&format!("AssetAtlas/{} (+https://github.com/renatofrlopes/", env!("CARGO_PKG_VERSION"))));
}
```

Also extend the config roundtrip test with `free_library`, `free_size: "4K"` and `last_tab: "polyhaven"`. Add an assertion that a config JSON missing these fields loads with `free_size == "2K"` and `last_tab == "fab"`.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib sources:: config::`. Expected: FAIL (it doesn't compile yet; the items are missing).
- [ ] **Step 3: Implement the items above.**
  - License labels: `CC0 1.0`, `CC BY 4.0`, and so on, with the creativecommons.org URLs.
  - `resolve_size`: compare by the number before `K`.
- [ ] **Step 4: Run the same command.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(sources): shared catalog types, licenses, size resolution`.

### Task 2: Library parsers (Poly Haven, ambientCG)

**Files:**
- Create: `src-tauri/src/sources/polyhaven.rs`, `src-tauri/src/sources/ambientcg.rs`
- Create: fixtures `src-tauri/src/sources/testdata/ph_assets.json`, `ph_files_texture.json`, `ph_files_model.json`, `ph_files_hdri.json`, `acg_page.json`, `acg_downloads.json`. These are small, hand-trimmed, real-shaped samples, with 2–3 assets each, shaped as described in the spec's Constraints section.

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `polyhaven::parse_catalog(json: &serde_json::Value) -> Vec<CatalogItem>`
    - Kinds: type 0 → Hdri, 1 → Material, 2 → Model.
    - `page_url`: `https://polyhaven.com/a/{id}`.
    - License: `cc0`. Author: the `authors` keys joined with ", ".
    - `sizes`: the `SIZES` entries whose width (n×1024) ≤ `max_resolution[0]`.
  - `polyhaven::plan_files(kind: Kind, files: &serde_json::Value, picked: &str) -> Option<DownloadPlan>`
  - `ambientcg::parse_page(json: &serde_json::Value) -> (Vec<CatalogItem>, Option<String>)`, which returns the items plus `nextPageHttp`.
    - Kinds: `material` → Material, `hdri` → Hdri, `3d-model` → Model, `decal` → Decal, anything else → Other.
    - Thumbnail: the `512-PNG` key, falling back to any thumbnail.
    - License: `cc0`. `page_url`: `https://ambientcg.com/view?id={id}`. `sizes`: empty.
  - `ambientcg::plan_download(kind: Kind, asset: &serde_json::Value, picked: &str) -> Option<DownloadPlan>`, which yields one `PlannedFile` with `unzip: true` and `rel_path` = the zip file name.

- [ ] **Step 1: Write failing tests.**
  - `ph_catalog_maps_kinds_and_sizes`: from the fixture, a texture asset gets `Kind::Material`, `sizes == ["1K","2K","4K","8K"]` when `max_resolution[0] = 8192`, and a thumbnail equal to `thumbnail_url`.
  - `ph_texture_plan_takes_png_maps_and_dx_normal`: for `"2K"`, the plan's `rel_path`s are the URL basenames of `Diffuse, nor_dx, Rough, AO, Displacement` (PNG), plus `arm` if present in the fixture. It contains no `nor_gl` file, every file has an `md5`, and `resolved_size == "2K"`.
  - `ph_texture_plan_falls_back_to_jpg_when_png_missing`: a fixture map with only a `jpg` format.
  - `ph_model_plan_includes_dependencies`: the plan has the fbx file plus one file per `include` entry, with `rel_path` equal to the include key, for example `textures/x_2k.jpg`.
  - `ph_hdri_plan_resolves_down`: for `"8K"`, where the fixture tops out at `4k`, the plan is the `4k` `hdr` file and `resolved_size == "4K"`.
  - `acg_page_maps_kinds_and_next`: a material, a decal and an `atlas` map to Material, Decal and Other, and `next` equals the fixture's `nextPageHttp`.
  - `acg_material_plan_prefers_png_zip`: with `downloads` holding `2K-JPG` and `2K-PNG`, picking `"2K"` gives the `2K-PNG` url with `unzip == true`.
  - `acg_model_plan_uses_sq`: with `LQ-2K-PNG`, `SQ-2K-PNG` and `HQ-2K-PNG`, picking `"2K"` gives `SQ-2K-PNG`.
  - `acg_other_without_sizes_takes_only_download`: a single download with attributes `"SBSAR"` gives that download, with `resolved_size` equal to its attributes.
- [ ] **Step 2: Run** `cargo test --lib sources::`. Expected: FAIL.
- [ ] **Step 3: Implement the parsers.**
  - Parsing is lenient: skip malformed entries, never panic.
  - ambientCG "best match" rule (from the spec): the exact size preferring PNG; otherwise the largest size not above the pick, preferring PNG; otherwise the only download. For models, SQ is preferred within a size.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(sources): Poly Haven and ambientCG parsers`.

### Task 3: Catalog fetch and cache

**Files:**
- Create: `src-tauri/src/sources/catalog.rs`

**Interfaces:**
- Consumes: Task 2 parsers, `config::write_json`.
- Produces:

```rust
#[derive(Serialize, Deserialize)] #[serde(rename_all = "camelCase")]
pub struct CachedCatalog { pub fetched_at: u64 /* unix secs */, pub items: Vec<CatalogItem> }
pub fn load(data_dir: &Path, lib: LibraryId) -> Option<CachedCatalog>;
pub fn save(data_dir: &Path, lib: LibraryId, c: &CachedCatalog) -> std::io::Result<()>;
pub fn is_stale(c: &CachedCatalog, now: u64) -> bool;          // older than 24 h
pub async fn fetch(http: &reqwest::Client, lib: LibraryId) -> Result<Vec<CatalogItem>, AppError>;
pub fn http_client() -> reqwest::Client;                        // user_agent(), 30 s timeout
```

- [ ] **Step 1: Write failing tests.**
  - `catalog_roundtrip_and_corrupt_is_none`: save, then load, returns equal items; a corrupt file loads as `None`.
  - `stale_after_24h`: `is_stale` is false at `fetched_at + 86_399` and true at `+ 86_401`.
  - `fetch_failure_keeps_cache` (Review Focus 3): a helper `refresh(data_dir, lib, fetched: Result<Vec<CatalogItem>, AppError>, now) -> (CachedCatalog, Option<String>)`.
    - Given an existing cache and `Err(Network)`, it returns the old cache plus `Some("Couldn't refresh: …")`, and leaves the file untouched.
    - Given `Ok(items)`, it saves and returns the new items with `None`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
  - `fetch`: Poly Haven requests `/assets?type=X` for `hdris`, `textures` and `models` and merges the results. ambientCG follows `nextPageHttp` until it's null, capped at 50 pages.
  - Network or parse errors become `AppError::Network`.
  - Make `refresh` a pure helper so the network isn't needed in tests.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(sources): catalog fetch and 24 h cache`.

### Task 4: Library folder, file downloader, safe unzip

**Files:**
- Create: `src-tauri/src/sources/folder.rs`, `src-tauri/src/sources/fetchfile.rs`
- Modify: `src-tauri/Cargo.toml` (add `md-5 = "0.10"` and `zip`, the latest major, default-features off plus `deflate`)

**Interfaces:**
- Consumes: Task 1 types, and `download::safe_join`, `download::Advance` and `AppError` from today's code.
- Produces:

```rust
// folder.rs
pub const DONE: &str = ".assetatlas.json";
pub const INCOMPLETE: &str = ".assetatlas-incomplete";
pub fn size_dir(root: &Path, lib: LibraryId, id: &str, size: &str) -> Result<PathBuf, AppError>; // id via safe_join
#[derive(Default, Serialize)] #[serde(rename_all = "camelCase")]
pub struct AssetState { pub complete: Vec<String>, pub incomplete: Vec<String> }
pub fn scan(root: &Path, lib: LibraryId) -> HashMap<String, AssetState>;   // asset id -> sizes
pub fn license_text(item: &CatalogItem) -> String;
pub fn finish(dir: &Path, item: &CatalogItem, size: &str, files: &[String]) -> Result<(), AppError>; // LICENSE.txt, DONE, remove INCOMPLETE
// fetchfile.rs
pub async fn fetch_file(http: &reqwest::Client, f: &PlannedFile, dir: &Path, tok: &CancellationToken, on: &(dyn Fn(Advance) + Sync)) -> Result<(), AppError>;
pub fn unzip_into(zip_path: &Path, dir: &Path) -> Result<Vec<String>, AppError>; // returns extracted rel paths; rejects escaping entries
```

- [ ] **Step 1: Write failing tests.**
  - `scan_reports_complete_and_incomplete_sizes`, on a temp dir:
    - `PolyHaven/a/2K/.assetatlas.json` and `PolyHaven/a/4K/.assetatlas.json` give `complete == ["2K","4K"]`.
    - `PolyHaven/b/2K/.assetatlas-incomplete` gives `incomplete == ["2K"]`.
    - A folder with neither marker is ignored.
  - `size_dir_rejects_traversal`: `size_dir(root, PolyHaven, "../x", "2K")` is an `Err`.
  - `license_text_has_credit_line`: for a CC0 Poly Haven item, the text contains the title, "CC0 1.0", the page URL, and a line starting `Credit:`.
  - `finish_writes_done_last_and_clears_incomplete`: after `finish`, DONE and LICENSE.txt exist and INCOMPLETE doesn't.
  - `unzip_rejects_escaping_entries` (Review Focus 2): build a zip in the test with the entry `../evil.txt`. `unzip_into` returns an `Err`, and no `evil.txt` exists outside `dir`.
  - `unzip_extracts_nested_entries`: an entry `sub/a.png` is extracted to `dir/sub/a.png`.
  - The following three run against a local `tokio` TCP test server in the test:
    - `fetch_file_resumes_from_part` (Review Focus 1): the server honors `Range` and serves bytes 5..; a `.part` with the first 5 bytes ends as the full file, and the `.part` is gone.
    - `fetch_file_restarts_when_range_ignored` (Review Focus 1): the server answers `200` with the full body to a `Range` request; the result is still exactly the full body, not duplicated.
    - `fetch_file_md5_mismatch_fails_and_removes_file` (Review Focus 5): a wrong `md5` gives `Err(HashMismatch)`, with neither the final file nor the `.part` left.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
  - `fetch_file` writes `<rel_path>.part`, sends `Range: bytes=<len>-` when a `.part` exists, and truncates on a `200` reply. It checks the size if one is known, and the md5 if one is given, then renames into place.
  - Cancellation is checked between chunks.
  - Network errors are retried up to 3 times with 1 s / 2 s / 4 s waits, as the manifest download does. An md5 mismatch deletes the file and counts as one attempt.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(sources): free-library folder, resumable file download, safe unzip`.

### Task 5: Commands and queue integration

**Files:**
- Create: `src-tauri/src/sources/commands.rs`
- Modify: `src-tauri/src/lib.rs` (register commands)
- Modify: `src-tauri/src/download.rs` (`JobInfo` gets `pub fn free(key, title, size) -> JobInfo` with kind `"free"`; no other behavior change)
- Modify: `src/api.ts` (types and wrappers below; `Progress.kind` adds `"free"`)
- Add the opener plugin, so Task 7 can open asset pages in the system browser:
  - `cargo add tauri-plugin-opener@2`
  - `npm install @tauri-apps/plugin-opener@^2`
  - `.plugin(tauri_plugin_opener::init())` in `lib.rs`
  - permission `"opener:allow-open-url"` in `src-tauri/capabilities/default.json`

**Interfaces:**
- Consumes: Tasks 1–4, `AppState.downloads` (`DownloadManager::spawn`), `AppState.asset_locks`, `download::{emit, Tracker}`.
- Produces Tauri commands (camelCase args):
  - `get_catalog(lib: String, refresh: bool) -> CatalogView { items, fetchedAt, note: Option<String> }`
    - Serves the cache. If the cache is missing, stale, or `refresh` is set, it fetches first.
    - On failure it returns the cache plus a note. If there's no cache and the fetch fails, it returns `Err`.
  - `get_free_states(lib: String) -> HashMap<String, AssetState>`
    - Returns empty when no folder is set.
  - `get_free_library() -> Option<String>` and `set_free_library(path: String)`.
  - `get_free_size() -> String` and `set_free_size(size: String)`, where size must be in `SIZES`.
  - `get_last_tab() -> String` and `set_last_tab(tab: String)`.
  - `start_free_download(lib: String, id: String, size: String) -> FreeStart`, where
    `FreeStart = "queued" | "alreadyComplete" | "alreadyQueued" | "noFolder"`.
    - It loads the item from the cached catalog, then fetches the asset's files: Poly Haven `/files/{id}`, ambientCG `?id=…&include=downloads`.
    - It plans with `picked = size` and checks `complete` for the resolved size.
    - It spawns on `downloads` with key `"<lib.key()>:<id>:<resolved>"`.
    - The job:
      1. Takes the asset lock on that key.
      2. Writes INCOMPLETE.
      3. Fetches each file with the `Tracker` (total = the sum of known sizes).
      4. Unzips zips and deletes them.
      5. Calls `finish`.
      6. Emits `done` / `failed` / `cancelled`, the same way `run_download` does.
- TS (`api.ts`): `CatalogItem`, `AssetState` and `CatalogView` interfaces mirroring the Rust ones, plus wrappers `api.getCatalog`, `getFreeStates`, `getFreeLibrary`, `setFreeLibrary`, `getFreeSize`, `setFreeSize`, `getLastTab`, `setLastTab` and `startFreeDownload`.

- [ ] **Step 1: Write failing tests** in `commands.rs`, for the pure helpers the commands use:
  - `queue_key_uses_resolved_size`: `queue_key(LibraryId::PolyHaven, "rock", "4K") == "polyhaven:rock:4K"`.
  - `start_decision_already_complete_when_resolved_size_on_disk` (Review Focus 4): `decide(plan_resolved = "4K", state.complete = ["4K"], folder = Some(..))` gives `AlreadyComplete`, and the same with `["2K"]` gives `Queue`.
  - `start_decision_no_folder`: `decide(.., folder = None)` gives `NoFolder`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement the commands, `queue_key` and `decide`, and register them.** `npm run build` must pass with the new `api.ts`.
- [ ] **Step 4: Run** `cargo test --lib` (all), `cargo clippy --all-targets -- -D warnings`, and `npm run build`. Expected: all green.
- [ ] **Step 5: Commit** `feat(sources): commands and queue integration for free downloads`.

### Task 6: UI shell with tabs

**Files:**
- Modify: `src/main.ts`, `src/styles.css`, `index.html` if needed

**Interfaces:**
- Consumes: `api.getLastTab` and `setLastTab`, and `renderFreeTab(lib, host)` from Task 7. Until Task 7 lands, a stub shows "Coming soon".
- Produces:
  - The shell: `#app` = `[tab bar, view host]`.
  - The queue host moves out of the Fab view to the bottom of the shell, rendered once and always visible.
  - `render()` (Fab) draws into the view host only.
  - The tab bar has `Fab | Poly Haven | ambientCG`, and the active tab is stored with `setLastTab`.
  - Signed out, the Fab tab shows the login screen inside the view host, while the tab bar and queue stay.
  - Progress rows with `kind: "free"` show `title` and the size from `engineVersion`. Their end states call `onFreeJobEnded()`, which Task 7 provides, instead of `refreshLocalState()`.

- [ ] **Step 1: Restructure as above.** Today's `render()` / `renderLogin()` keep their content but target the view host.
- [ ] **Step 2: Run** `npm run build`. Expected: success.
- [ ] **Step 3: Manual check in `npm run tauri dev`, recording a screenshot.**
  - The Fab tab behaves as before: list, search, download, queue.
  - Switching tabs works, and the app reopens on the last tab used.
  - Logging out leaves the tabs usable.
- [ ] **Step 4: Commit** `feat(ui): tab shell with the queue always visible`.

### Task 7: Free-library tab UI

**Files:**
- Create: `src/free.ts`
- Modify: `src/main.ts` (wire up `renderFreeTab`, `onFreeJobEnded`), `src/styles.css`

**Interfaces:**
- Consumes: the Task 5 api and the Task 6 shell.
- Produces: `export function renderFreeTab(lib: "polyhaven" | "ambientcg", host: HTMLElement, toast: (m: string) => void): void` and `export function onFreeJobEnded(): void`.

- [ ] **Step 1: Build the tab.**
  - **Header:** the folder path, a Change button (dialog `open({directory: true})` → `setFreeLibrary`), and Refresh.
  - **Toolbar:**
    - search: case-insensitive, every word must appear in title, tags or categories;
    - type chips: All plus only the kinds present, labelled Materials, HDRIs, Models, Decals, Other;
    - All / Downloaded / Missing, where Downloaded means any size complete;
    - size picker (`SIZES`, persisted with `setFreeSize`);
    - license select, defaulting to "Commercial use" (`cc0` or `by`), with "Commercial incl. share-alike / no-derivatives" and "All licenses".
  - **Rows,** paged by 200 like Fab:
    - thumbnail as `<img loading="lazy">`;
    - title, which opens `pageUrl` in the system browser with `openUrl` from `@tauri-apps/plugin-opener`, added in Task 5;
    - kind, categories (first 3), and a license badge;
    - ✔ with sizes, or ◐;
    - a Download button.
  - **Download button:**
    - `noFolder` → prompt for a folder, then retry once;
    - `alreadyComplete` → toast "Already downloaded at <size>.";
    - `alreadyQueued` → toast "Already in the queue.".
  - **Footer:** on Poly Haven, "Powered by Poly Haven" linking to https://polyhaven.com. On ambientCG, "Assets from ambientCG.com (CC0)".
  - Show the "Couldn't refresh" note if one is returned.
  - Show a loading state the first time a catalog is fetched.
- [ ] **Step 2: Run** `npm run build`. Expected: success.
- [ ] **Step 3: Manual end-to-end check in `npm run tauri dev`,** with a scratch library folder in the scratchpad:
  1. Poly Haven: download one texture at 1K. Expected: the files and LICENSE.txt are in `PolyHaven/<id>/1K/`, the row shows ✔ 1K, and the queue shows progress.
  2. ambientCG: download one material at 1K. Expected: it's extracted with no zip left, and shows ✔.
  3. Cancel a 4K download midway, then retry. Expected: it resumes and ends with ✔.
  4. Switch the app offline by blocking the network, or test with a stale cache: the cached catalog still shows.
  5. Switch between the light and dark themes.
- [ ] **Step 4: Commit** `feat(ui): Poly Haven and ambientCG tabs`.

### Task 8: README and release

**Files:**
- Modify: `README.md` (features: the free libraries and the credits; "Where things are stored": the free-library folder and the catalog cache; Layout: `sources/`)

- [ ] **Step 1: Update the README.** Credit Poly Haven ("Powered by Poly Haven") and ambientCG.
- [ ] **Step 2: Run** `cargo test --lib`, clippy and `npm run build`. Expected: green.
- [ ] **Step 3: Commit** `docs: free libraries`, open a PR, and wait for CI on all three systems to pass. Merge, bump the version, and tag the release (v0.4.0) only with the owner's go-ahead.
