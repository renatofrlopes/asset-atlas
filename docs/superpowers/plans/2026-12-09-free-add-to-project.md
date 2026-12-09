# Add Free Assets to Unreal, Unity and Godot Projects Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Free-asset rows get **Add to project**. It copies the asset into an Unreal, Unity or Godot project, with normal maps converted to the engine's style. The same pull request also bumps the app to 0.6.0.

**Architecture:**
- `projects.rs` learns three engines. `UeProject` gains an `engine` field, and the Unity Hub and Godot project lists are parsed alongside Unreal's recent list.
- A new `freecopy.rs` holds pure planning: destination, which files, which normals to skip, flip or rename, and which size.
- A new `normals.rs` flips the green channel for PNG, JPG and EXR.
- The commands `check_free_add` and `start_free_add` run one queue job per add. The job downloads first if needed, reusing `download_free`, then copies.

**Tech Stack:** Tauri v2, Rust (`image` crate, PNG + JPEG + EXR features only), TypeScript + Vite.

**Spec:** `docs/superpowers/specs/2026-12-09-free-add-to-project-design.md`

## Global Constraints

- Destinations:
  - Unreal `<project>/Content/AssetAtlas/<Library>/<id>/`
  - Unity `<project>/Assets/AssetAtlas/<Library>/<id>/`
  - Godot `<project>/assetatlas/<lib key>/<id>/`
  - `<Library>` is `LibraryId::folder()` (`PolyHaven`, `ambientCG`); `<lib key>` is `LibraryId::key()`.
- Never copy `.assetatlas.json` or `.assetatlas-incomplete`. Never modify the library folder.
- Normal styles: Unreal wants DirectX; Unity and Godot want OpenGL. Style tokens, case-insensitive:
  `nor_dx` / `nor_gl` (Poly Haven) and `NormalDX` / `NormalGL` (ambientCG).
- If the folder holds a model file (`.fbx`, `.gltf`, `.glb`, `.obj`, `.blend`), flipped normals keep their names. Otherwise they are renamed to the new style's token, and a JPG becomes `.png`.
- A flipped JPG that keeps its name (model texture) is written as JPEG at quality 95.
- Unconvertible normal maps are copied unchanged and counted; the copy doesn't stop.
- Size choice:
  1. The size the setting resolves to (`sources::resolve_size(item.sizes, setting)`), if downloaded.
  2. Else the downloaded size numerically closest to it, larger on a tie.
  3. Else download the resolved size.
- Done messages (exact):
  - Unreal: `Added to {name}. Unreal will offer to import it: now if it's open, otherwise at its next start.`
  - Unity and Godot: `Added to {name}. It's imported when you switch back to the editor.`
  - With conversion failures, append ` {n} normal map(s) couldn't be converted for {Engine}.`
- `extraProjects` config stays `Vec<PathBuf>`. The engine is detected from the path: a `.uproject` file is Unreal, a folder with `project.godot` is Godot, a folder with `ProjectSettings/ProjectVersion.txt` is Unity. A `project.godot` file path means its folder.
- Fab's Add to project shows only Unreal projects.
- Version 0.6.0 in `package.json`, `package-lock.json` (2 places), `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`.
- Commits: author `renatofrlopes <22158424+renatofrlopes@users.noreply.github.com>`, trailer only `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Branch `feat/free-add-to-project`; merge by pull request (main is protected).
- Don't edit files with PowerShell `Get-Content`/`Set-Content`. Bash builds: `node node_modules/typescript/bin/tsc && node node_modules/vite/bin/vite.js build`.

## Review Focus

1. **Paths from Unity Hub and Godot are forward-slash and may differ in case from disk.** They must resolve to one project entry, not duplicates of a hand-added one. Pinned in Task 1 (`unity_and_godot_paths_dedupe_with_extras`).
2. **Re-adding the same asset to the same project** must not prompt for conflicts when nothing changed, including flipped normals. Rule: an existing flipped output that is non-empty and newer than its source counts as identical. Pinned in Task 4 (`readd_is_identical_including_flipped`).
3. **An ambientCG folder that also holds a preview `<id>.png` and `.usda`/`.mtlx` files:** these copy unchanged and aren't mistaken for normals. Pinned in Task 2 (`non_normal_files_untouched`).
4. **A 16-bit PNG normal stays 16-bit after flipping** (Poly Haven's are 16-bit), rather than being silently reduced to 8-bit. Pinned in Task 3 (`flip_png16_keeps_depth`).
5. **The download step fails** (offline): the job ends "failed" with the reason, and no files are written to the project. Checked end to end in Task 6.

---

### Task 1: Three engines in project discovery

**Files:** Modify `src-tauri/src/projects.rs`, `src-tauri/src/platform.rs` (list-file locations), `src/api.ts`.

**Interfaces:**
- Produces:
  - `#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)] #[serde(rename_all = "camelCase")] pub enum Engine { Unreal, Unity, Godot }`
  - `UeProject.engine: Engine`. `path` is the `.uproject` file for Unreal and the project folder for Unity/Godot; `dir` is always the folder.
  - `pub fn parse_unity_hub(json: &str) -> Vec<(PathBuf, Option<String>)>`: path and last-opened time (Hub's `lastModified` in ms, rendered as an ISO-like sortable string).
  - `pub fn parse_godot_projects(cfg: &str) -> Vec<PathBuf>`: one per `[section]` header.
  - `pub fn unity_version(project_version_txt: &str) -> Option<String>` (`m_EditorVersion: 6000.0.23f1` gives `6000.0.23f1`).
  - `pub fn godot_version(project_godot: &str) -> Option<String>` (`config/features=PackedStringArray("4.4", "Forward Plus")` gives `4.4`).
  - `pub fn project_at_any(path: &Path, last_opened: Option<String>) -> Option<UeProject>`: detects the engine as in Global Constraints.
  - `discover` gains Unity and Godot sources. The order is: Unreal recent, Unity Hub, Godot (each newest first), then extras by name.
  - `add_project(path)` accepts any project kind. Error text: `"That isn't an Unreal, Unity or Godot project."`
  - TS: `export type Engine = "unreal" | "unity" | "godot"`, and `UeProject.engine: Engine`.

- [ ] **Step 1: Failing tests** in `projects.rs` tests:
  - `parse_unity_hub_reads_paths`: input `{"data":{"C:/P/Game":{"path":"C:/P/Game","lastModified":1700000000000,"version":"6000.0.23f1"}}}` gives one entry, path `C:/P/Game`, `Some(time)`.
  - `parse_godot_projects_reads_sections`: `"[C:/G/Proj]\n\nfavorite=false\n[D:/x]\n"` gives two paths.
  - `unity_and_godot_versions`: the two examples above give `6000.0.23f1` and `4.4`. A missing line gives `None`.
  - `project_at_any_detects_each_engine`: build a temp dir with a `.uproject` file, a Unity folder and a Godot folder; each gets the right `engine`, `dir` and `name` (the folder name for Unity/Godot). A plain folder gives `None`. A `project.godot` file path gives its folder.
  - `unity_and_godot_paths_dedupe_with_extras`: a Unity project listed by the Hub with `/` separators and also in `extra` appears once.
- [ ] **Step 2:** Run `cd src-tauri && cargo test --lib projects::`. Expected: compile errors.
- [ ] **Step 3:** Implement. The list-file locations go in `platform.rs` next to the Epic roots:
  - Windows: `%APPDATA%\UnityHub\projects-v1.json` and `%APPDATA%\Godot\projects.cfg`
  - macOS: `~/Library/Application Support/UnityHub/projects-v1.json` and `~/Library/Application Support/Godot/projects.cfg`
  - Linux: `~/.config/UnityHub/projects-v1.json` and `~/.local/share/godot/projects.cfg`

  A missing file contributes nothing.

  The Fab picker filters by engine in the frontend (Task 5). `check_add_to_project`/`start_add_to_project` reject a non-Unreal project with `"Fab assets can only be added to Unreal projects."`
- [ ] **Step 4:** `cargo test --lib` passes; `cargo clippy --all-targets -- -D warnings` is clean.
- [ ] **Step 5:** Commit `feat(projects): find Unity and Godot projects`.

### Task 2: Copy planning (`freecopy.rs`)

**Files:** Create `src-tauri/src/freecopy.rs`; `lib.rs` (`pub mod freecopy;`).

**Interfaces:**
- Consumes: `Engine`, `UeProject` (Task 1); `sources::{LibraryId, folder::{DONE, INCOMPLETE}, folder::AssetState}`.
- Produces:
  - `pub fn dest_dir(p: &UeProject, lib: LibraryId, id: &str) -> PathBuf`
  - `pub enum Style { Dx, Gl }`, `pub fn wanted(e: Engine) -> Style`, `pub fn style_of(file_name: &str) -> Option<Style>`
  - `#[derive(Debug, Clone, PartialEq)] pub struct Action { pub src: String, pub dst: String, pub flip: bool }`. Paths are relative and `/`-separated.
  - `pub fn plan_actions(files: &[String], e: Engine) -> Vec<Action>`. `files` are the relative paths in the size folder.
  - `pub fn choose_size(state: Option<&AssetState>, resolved: &str) -> Option<String>`. `None` means download.

- [ ] **Step 1: Failing tests:**
  - `dest_dirs`: Unreal `Content/AssetAtlas/PolyHaven/brick_wall_001`; Unity `Assets/AssetAtlas/ambientCG/Bricks076`; Godot `assetatlas/polyhaven/brick_wall_001`.
  - `markers_never_copied`: `.assetatlas.json` and `.assetatlas-incomplete` are absent from the actions.
  - `ambientcg_keeps_matching_normal`: files `Bricks076_2K-PNG_NormalDX.png`, `Bricks076_2K-PNG_NormalGL.png` and `Bricks076_2K-PNG_Color.png`. Unreal keeps DX (no flip) and drops GL; Unity keeps GL and drops DX. Color is kept for both.
  - `polyhaven_material_flips_and_renames`: `brick_wall_001_nor_dx_2k.png` for Godot gives `{dst: "brick_wall_001_nor_gl_2k.png", flip: true}`. For Unreal it's unchanged with no flip.
  - `jpg_material_normal_becomes_png`: `x_nor_dx_2k.jpg` for Unity gives dst `x_nor_gl_2k.png`, flip.
  - `model_textures_keep_names`: files `Armchair_01.fbx` and `textures/Armchair_01_nor_gl_2k.exr`. Unreal gives `{dst: same path, flip: true}`; Unity gives no flip.
  - `non_normal_files_untouched`: `Bricks076.png`, `Bricks076.usda`, `Bricks076.mtlx` and `LICENSE.txt` are copied with the same names and no flip.
  - `choose_size_rules`: with complete `["4K"]` and resolved `"2K"` the result is `Some("4K")`; with `["1K","4K"]` and `"2K"` it's `Some("1K")` (|1−2|=1 < |4−2|=2); with `["1K","3K"]` and `"2K"` it's `Some("3K")` (a tie, so the larger); with `["2K","4K"]` and `"2K"` it's `Some("2K")`; with nothing complete it's `None`.
- [ ] **Step 2:** Run `cargo test --lib freecopy::`. Expected: compile errors.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Tests pass; clippy is clean.
- [ ] **Step 5:** Commit `feat(freecopy): plan which files go to each engine`.

### Task 3: Green-channel flip (`normals.rs`)

**Files:** Create `src-tauri/src/normals.rs`; `Cargo.toml` (`image = { version = "0.25", default-features = false, features = ["png", "jpeg", "exr"] }`).

**Interfaces:**
- Produces:
  - `pub fn flip_green(src: &Path, dst: &Path) -> Result<(), FlipError>`. The output format comes from `dst`'s extension (png, jpg/jpeg, exr).
  - `pub enum FlipError { Unsupported, Io(std::io::Error), Image(String) }`

- [ ] **Step 1: Failing tests** (images built in memory and written to a temp dir):
  - `flip_png8`: an RGBA8 pixel `(10, 20, 30, 40)` becomes `(10, 235, 30, 40)`.
  - `flip_png16_keeps_depth`: an RGB16 pixel `(1000, 2000, 3000)` becomes `(1000, 63535, 3000)`, and the output is still 16-bit.
  - `flip_jpg_to_png`: a 4×4 JPG of a flat colour `(128, 64, 200)` becomes a PNG where green is within ±3 of 191.
  - `flip_exr`: an RGB32F pixel `(0.5, 0.25, 1.0)` gives green `0.75`.
  - `unsupported_ext`: a `.tga` source gives `Err(FlipError::Unsupported)`.
- [ ] **Step 2:** Run `cargo test --lib normals::`. Expected: compile errors.
- [ ] **Step 3:** Implement. Decode with `image::open` and match on `DynamicImage` variants to keep bit depth: 8-bit gives `255 - g`, 16-bit gives `65535 - g`, f32 gives `1.0 - g`. Write to `dst.part`, then rename.
- [ ] **Step 4:** Tests pass; clippy is clean; `cargo build` still succeeds on CI's targets (no C dependencies added).
- [ ] **Step 5:** Commit `feat(normals): flip a normal map between DirectX and OpenGL`.

### Task 4: Commands and the add job

**Files:** Modify `src-tauri/src/freecopy.rs`, `src-tauri/src/sources/commands.rs` (make `download_free` and the plan step callable), `src-tauri/src/lib.rs`.

**Interfaces:**
- Consumes: Tasks 1–3; `sources::commands::{download_free, …}`, `folder::{size_dir, scan}`, `copy::{copy_one_with, ConflictPolicy}`, `download::JobInfo`.
- Produces:
  - `pub struct FreeCopyPlan { pub actions: Vec<Action>, pub conflicts: Vec<String>, pub identical: usize, pub total_bytes: u64 }`
  - `pub fn plan_free_copy(src: &Path, dst: &Path, e: Engine) -> std::io::Result<FreeCopyPlan>`. An existing non-flip destination with equal size and SHA-1 is identical. An existing flip destination that is non-empty and modified at or after the source is identical. Any other existing destination is a conflict.
  - `#[serde(rename_all="camelCase")] pub struct FreeAddCheck { pub size: String, pub needs_download: bool, pub conflicts: usize }`
  - Command `check_free_add(lib: String, id: String, project_path: String) -> Result<FreeAddCheck, String>`. Errors: `"noFolder"` when no library folder is set; `"Unknown project."`.
  - Command `start_free_add(app, lib, id, project_path, policy: ConflictPolicy) -> Result<bool, String>`. It returns false when a job for this key is already queued. Job key: `freecopy:<lib>:<id>:<project dir>`; `JobInfo { kind: "copy", target: Some(project name), title: item title, engine_version: size }`.
  - The job: if `needs_download`, run the download into the library (progress state `"downloading"`), then copy. Flips run on `spawn_blocking`; plain files use `copy_one_with`; `Unsupported` falls back to a plain copy and is counted. It emits `"done"` with the exact message from Global Constraints.
- [ ] **Step 1: Failing tests** (temp dirs):
  - `plan_free_copy_conflicts_and_identical`: one identical plain file, one differing plain file (a conflict) and one new file give `identical == 1`, `conflicts == [that one]`.
  - `readd_is_identical_including_flipped`: run the real copy (call the copy helper directly) for Unity, then `plan_free_copy` again gives `conflicts` empty, and `identical` equals the action count.
  - `skip_policy_keeps_existing`: a conflicting file with `Skip` is left as is.
- [ ] **Step 2:** Run. Expected: compile errors.
- [ ] **Step 3:** Implement. Factor the copy loop as `pub async fn copy_actions(src, dst, plan, policy, tok, on_bytes) -> Result<(usize, usize), AppError>`, returning copied and unconvertible counts, so the tests can call it.
- [ ] **Step 4:** `cargo test` passes and clippy is clean.
- [ ] **Step 5:** Commit `feat(freecopy): add a free asset to a project, downloading first if needed`.

### Task 5: UI

**Files:** Modify `src/api.ts`, `src/main.ts`, `src/free.ts`, `src/styles.css`.

**Interfaces:**
- Consumes: Task 1 `Engine`; Task 4 commands.
- Produces:
  - `api.checkFreeAdd(lib, id, projectPath): Promise<FreeAddCheck>` and `api.startFreeAdd(lib, id, projectPath, policy): Promise<boolean>`.
  - `pickProject(opts: { engines: Engine[]; title: string })`.
    - Rows show the engine label, e.g. "UE 5.8", "Unity 6000.0.23f1", "Godot 4.4", or the engine name alone with no version.
    - The empty text is "No projects found. Browse for one below."
    - Buttons: "Browse for .uproject…", shown when Unreal is allowed; "Browse for a project folder…", shown when Unity or Godot is allowed (a directory dialog).
  - `free.ts`: `export function setFreeAddHandler(fn: (lib: LibraryKey, item: CatalogItem) => void)`. `row()` gains an "Add to project" button next to Download (both tabs and the All tab).
- [ ] **Step 1:** Fab's `addToProject` calls `pickProject({ engines: ["unreal"], title: "Add to which project?" })`.
- [ ] **Step 2:** `addFreeToProject(lib, item)` in `main.ts`:
  1. `pickProject({ engines: ["unreal","unity","godot"], title: "Add to which project?" })`.
  2. `checkFreeAdd`. On `"noFolder"`, run the same folder chooser free.ts uses (export it as `chooseFreeFolder(): Promise<boolean>`), then retry once.
  3. If `conflicts > 0`, show the same Overwrite/Skip dialog Fab uses.
  4. `startFreeAdd`. False means toast "Already in the queue."
  5. When a `copy` job whose key starts with `freecopy:` reaches `done`, toast its message.
- [ ] **Step 3:** Build: `node scripts/check-encoding.mjs && node node_modules/typescript/bin/tsc && node node_modules/vite/bin/vite.js build`. Expected: success.
- [ ] **Step 4:** Commit `feat(ui): Add to project for free assets (Unreal, Unity, Godot)`.

### Task 6: End-to-end check, docs and version 0.6.0

**Files:** `README.md`, the version files listed in Global Constraints.

- [ ] **Step 1: Dev app with scratch projects.**
  - Create scratch projects in the scratchpad: `ue/Scratch.uproject` (`{"EngineAssociation":"5.8"}`), `unity/` (`Assets/` and `ProjectSettings/ProjectVersion.txt`) and `godot/project.godot`.
  - Add them with "Browse…" in the picker.
  - Use a scratch library folder.
  - If memory is low, stop and tell the user.
- [ ] **Step 2: Check and record:**
  - a Poly Haven material to Unity: files are present, the `nor_gl` file exists, and no `nor_dx`. The flipped file is compared with Poly Haven's own `nor_gl` at the same size (fetched to the scratchpad), within ±1 per channel.
  - an ambientCG material to Unreal: only `NormalDX`.
  - a Poly Haven model to Unreal: the texture keeps its name and is flipped.
  - not downloaded yet: the job shows the download, then the copy.
  - adding again: no conflict prompt.
  - a changed destination file: the Overwrite/Skip prompt; Skip keeps it.
  - Fab Add to project lists only Unreal projects.
  - download failure: run the app with networking blocked for that request (or point it at an unreachable size) to show "failed" and no files in the project. If that can't be arranged safely, skip it and say so.
- [ ] **Step 3:** README: a features line ("Add free assets to Unreal, Unity or Godot projects, with normal maps converted for each engine") and a usage step.
- [ ] **Step 4:** Bump to 0.6.0 in all six places; `cargo check` refreshes nothing else.
- [ ] **Step 5:** Restore config (`extraProjects`, `freeLibrary`, `lastTab`) and remove the scratch files; commit `docs: add to project for free assets` and `release: v0.6.0 (free assets into Unreal, Unity and Godot)`.
