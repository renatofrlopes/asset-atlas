# Add to Project Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Copy VaultCache assets into a chosen Unreal project (downloading them first if needed), with version warnings, conflict handling and progress in the existing queue.

**Architecture:** New `projects.rs` (discover projects, read engine version) and `copy.rs` (scan source, detect conflicts, copy with `.part` + cancel) in `src-tauri/src`. Copy jobs run through the existing `DownloadManager`, keyed `copy:{assetId}:{projectPath}`, and emit `download-progress` events with a `kind` field. Frontend adds a project picker, warning/conflict dialogs and copy rows in the queue.

**Tech Stack:** existing (Rust/Tauri 2/tokio; TypeScript/Vite).

**Spec:** `docs/superpowers/specs/2026-12-09-add-to-project-design.md`

## Global Constraints

- VaultCache is never modified by a copy; only reads.
- Never overwrite a differing project file without the user's choice; files land under real names only after a full copy.
- Never copy `.fabmd-incomplete` or `*.part` from the source.
- Project discovery source: every `%LOCALAPPDATA%\UnrealEngine\<ver>\Saved\Config\WindowsEditor\EditorSettings.ini`, lines `RecentlyOpenedProjectFiles=(ProjectName="…",LastOpenTime=YYYY.MM.DD-HH.MM.SS)`; extra projects in `config.json` key `extraProjects`.
- Warning copy (verbatim from spec):
  - older: "This asset is for UE {a} and the project is UE {p}. The editor will try to upgrade it on load — usually works, but it might not."
  - newer: "Unreal can't load assets saved by a newer engine. Copying UE {a} assets into a UE {p} project will most likely not work. Copy anyway?"
  - unknown: "Couldn't tell this project's engine version. Copy anyway?"
- Up to 4 files copied at once per job; copy jobs share the asset-concurrency setting.

## Review Focus

1. Project folder on another drive than the VaultCache, or path with spaces/unicode → copy works (rename is same-dir, `.part` lives next to the target). (Task 2 test `copies_into_nested_dirs_with_spaces`.)
2. Asset needs downloading first and the project already has differing files → nothing silently overwritten: policy defaults to Skip, done message says "N differing files kept". (Task 3 ruling; Task 2 test `skip_policy_keeps_differing_files`.)
3. `.uproject` with a source-build GUID or malformed JSON → listed with version "unknown", never crashes discovery. (Task 1 test `uproject_version_unknown_for_guid_or_garbage`.)
4. Recent-projects entries pointing to deleted projects, or the same project in several engine inis → shown once, missing ones dropped. (Task 1 test `merges_dedupes_and_drops_missing`.)
5. Cancel mid-copy → project has no partially written file under its real name. (Task 2 test `cancel_leaves_no_partial_real_files`.)

---

### Task 1: Project discovery

**Files:** Create `src-tauri/src/projects.rs`; Modify `src-tauri/src/config.rs` (add `extra_projects: Vec<PathBuf>`, serde default), `src-tauri/src/lib.rs`.

**Interfaces — Produces:**
- `struct UeProject { name: String, path: String /* .uproject */, dir: String, engine_version: Option<String>, last_opened: Option<String> }` (serde camelCase)
- `fn parse_recent(ini: &str) -> Vec<(PathBuf, String /*LastOpenTime*/)>`
- `fn uproject_version(json: &str) -> Option<String>` — `EngineAssociation` if it matches `^\d+\.\d+$`.
- `fn discover(local_appdata: &Path, extra: &[PathBuf]) -> Vec<UeProject>` — dedupe by lowercase path with `/`→`\`, drop non-existing, sort detected by `last_opened` desc then extras by name.
- Commands: `list_projects() -> Vec<UeProject>`, `add_project(path: String) -> Result<UeProject, String>` (validates `.uproject` exists, saves to `extraProjects`).

- [ ] **Step 1: Failing tests:** `parses_recent_lines` (two lines incl. path with spaces → 2 tuples, time `2026.12.09-00.41.53`), `uproject_version_unknown_for_guid_or_garbage` (`{"EngineAssociation":"5.8"}`→`Some("5.8")`, `"{A1B2-...}"`→None, `"nope"`→None), `merges_dedupes_and_drops_missing` (two version dirs listing the same project with different case/slashes + one missing path + one extra → 2 projects, newest first, extra last).
- [ ] **Step 2:** `cargo test --lib projects` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** → PASS; full suite green.
- [ ] **Step 5:** Commit `feat: discover Unreal projects`.

### Task 2: Copy engine

**Files:** Create `src-tauri/src/copy.rs`.

**Interfaces — Produces:**
- `enum VersionCheck { Same, AssetOlder, AssetNewer, Unknown }`; `fn check_versions(asset: &str, project: Option<&str>) -> VersionCheck` (numeric compare via `library::version_key`).
- `struct CopyPlan { files: Vec<CopyItem>, total_bytes: u64, identical: usize, conflicts: Vec<String> }`, `struct CopyItem { rel: String, size: u64, conflict: bool }`.
- `fn plan_copy(src_content: &Path, dst_content: &Path) -> io::Result<CopyPlan>` — walks `src_content` recursively, skips `.fabmd-incomplete`/`*.part`; for each, dst missing → copy; same size + same SHA1 → identical (not in `files`); else conflict.
- `enum ConflictPolicy { Overwrite, Skip }`.
- `async fn copy_files(src_content, dst_content, plan: &CopyPlan, policy, cancel: &CancellationToken, on_bytes) -> Result<CopyOutcome, AppError>`; `CopyOutcome { copied: usize, skipped_conflicts: usize }`; copies to `<dst>.part` (via `tokio::fs::copy`), renames; 4 at a time; cancel → `Err(Cancelled)`.

- [ ] **Step 1: Failing tests:** `version_check_cases` (5.7 vs 5.8 → AssetOlder, 5.8 vs 5.6 → AssetNewer, same, None → Unknown), `plan_detects_identical_and_conflicts` (src a,b,c; dst has identical a, differing b → files [b(conflict), c], identical 1, conflicts ["Content/…b"] relative to Content), `plan_ignores_marker_and_part`, `copies_into_nested_dirs_with_spaces`, `skip_policy_keeps_differing_files` (b unchanged, outcome.skipped_conflicts==1), `overwrite_policy_replaces`, `cancel_leaves_no_partial_real_files` (cancel before start → Err(Cancelled), no new real-named files).
- [ ] **Step 2:** `cargo test --lib copy` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** → PASS; suite green; clippy clean.
- [ ] **Step 5:** Commit `feat: copy engine for adding assets to projects`.

### Task 3: Add-to-project commands and queue integration

**Files:** Modify `src-tauri/src/download.rs` (extract `pub async fn ensure_downloaded(app, job, tok) -> Result<PathBuf /*cache folder*/, AppError>` from `run_download_inner` so copy jobs can reuse it; `Progress` gains `kind: "download" | "copy"` and `target: Option<String>`), Create `src-tauri/src/add.rs`, Modify `lib.rs`.

**Interfaces — Produces:**
- `struct AddCheck { asset_id, title, use_version: String, needs_download: bool, version_check: VersionCheck, message: Option<String> /*warning text*/, conflicts: usize /*0 when needs_download*/ }`.
- Command `check_add_to_project(asset_ids: Vec<String>, project_path: String, preferred: HashMap<String,String> /*assetId→selected version*/) -> Result<Vec<AddCheck>, String>` — picks version per spec rule (selected if downloaded, else downloaded closest to project version by |key diff|, else selected → needs_download); for downloaded ones runs `plan_copy` to count conflicts.
- Command `start_add_to_project(asset_ids, project_path, preferred, policy: ConflictPolicy) -> Vec<String /*rejected*/>` — enqueues job key `copy:{assetId}:{projectPath}`; job: emit `queued` → (if needed) `ensure_downloaded` with `downloading` progress → `plan_copy` → `copy_files` with state `copying` → `done` (message "Copied N files" + ", kept M differing files" when skipped).
- Ruling carried from planning: assets downloaded inside the job use the chosen policy; when no conflicts were known upfront the UI sends `Skip`, so nothing is overwritten silently.

- [ ] **Step 1: Failing test** in `add.rs`: `choose_version_rules` for a pure `fn choose_version(item:&LibraryItem, selected:&str, project:Option<&str>) -> (String, bool /*needs_download*/)` — selected downloaded → (selected,false); selected not downloaded, downloaded ["5.6","5.8"], project 5.7 → ("5.6" or "5.8" tie → prefer the not-newer one "5.6", false); none downloaded → (selected, true); incomplete counts as not downloaded.
- [ ] **Step 2:** `cargo test --lib add` → FAIL.
- [ ] **Step 3:** Implement `choose_version`, the extraction and the commands.
- [ ] **Step 4:** Suite green; existing download tests unchanged and passing; clippy clean.
- [ ] **Step 5:** Commit `feat: add-to-project commands and copy jobs`.

### Task 4: UI

**Files:** Modify `src/api.ts`, `src/main.ts`, `src/styles.css`.

- Row button "Add to project" (shown when the row has any version), footer button "Add selected to project".
- Picker dialog: list from `list_projects()` (name, UE version or "unknown", path muted), "Browse for .uproject…" (dialog filter `uproject`) → `add_project`.
- After picking: `check_add_to_project`; if any `message` → warning dialog listing each title + message with [Copy anyway] [Cancel]; if any `conflicts > 0` → dialog "N files in the project differ from the cache" [Overwrite all] [Skip existing] [Cancel]; else policy `skip`. Then `start_add_to_project`.
- Queue rows for `kind: "copy"` show "→ {target}" and state text "Copying"; keys include target so download and copy rows coexist.
- [ ] **Step 1:** Implement. **Step 2:** `npm run build` → no errors. **Step 3:** Manual run: add a downloaded title to a detected 5.8 project (expect no warning), add a 5.7 title to the 5.8 project (older warning), re-add the same title (all identical → "Copied 0 files"). **Step 4:** Commit `feat: add to project UI`.
