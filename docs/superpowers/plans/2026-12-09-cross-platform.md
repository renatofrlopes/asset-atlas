# macOS and Linux Support Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Run Fab Multi-Downloader on Windows, macOS and Linux, with all three installers built by GitHub Actions.

**Architecture:** A new `platform.rs` computes per-OS Epic/Unreal folder roots as pure data; `vault.rs` and `projects.rs` take those roots instead of `%LOCALAPPDATA%`. Keyring gains macOS/Linux backends with a visible fallback when saving fails. Packaging targets and two GitHub workflows (tests on 3 OSes; tag-triggered release) finish it.

**Tech Stack:** Rust (Tauri 2, keyring 3, dirs 6), TypeScript UI, GitHub Actions with `tauri-apps/tauri-action@v0`.

**Spec:** `docs/superpowers/specs/2026-12-09-cross-platform-design.md`

## Global Constraints

- Windows behavior unchanged; `cargo test --manifest-path src-tauri/Cargo.toml --lib` stays green (60 tests before this plan).
- Nothing identifying the user in files, tests, commits or binaries: commit author `renatofrlopes`, no session-link trailers, generic sample paths/names in tests.
- Unverified macOS paths must degrade to "not found" (user picks the folder), never panic.
- Fallback copy, verbatim: "Couldn't save your sign-in to the system keychain, so you'll need to sign in again next time."
- Clippy clean: `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`.

## Review Focus

1. Manifest paths with backslashes on macOS/Linux → files go into real subfolders, never a file literally named `Content\a.uasset` (Task 2 test `safe_join_treats_backslash_as_separator`).
2. Linux without a running Secret Service → sign-in works this session, warning shown, no crash (Task 3 test `persist_session_reports_failure`).
3. macOS launcher/editor files missing or at other paths → VaultCache/projects "not found", app asks the user (Task 1 test `mac_roots_missing_files_detect_nothing`).
4. Case-sensitive file systems with `Pack UE_5.7` and `pack UE_5.7` → the exactly named folder is used (Task 2 test `resolve_folder_prefers_exact_case`).
5. Two projects on Linux differing only by case → both listed (Task 2 test `discover_keeps_case_distinct_projects_on_linux`).

---

### Task 1: Per-OS Epic roots

**Files:**
- Create: `src-tauri/src/platform.rs` (register `mod platform;` in `lib.rs`)
- Modify: `src-tauri/src/vault.rs` (`detect_vault`, `eglv2_vault`, `classic_vault`), `src-tauri/src/projects.rs` (`discover`, `list_projects`), `src-tauri/src/add.rs:144-150` (`project_for`), `src-tauri/src/library.rs:238` (`effective_vault`)

**Interfaces:**
- Produces:
  - `pub enum Os { Windows, Mac, Linux }` with `pub fn current() -> Os`
  - `pub struct EpicRoots { pub os: Os, pub settings: PathBuf, pub eglv2: Option<PathBuf>, pub launcher_cfg_prefix: &'static str, pub editor_cfg: &'static str, pub default_vault: Option<PathBuf> }`
  - `pub fn EpicRoots::for_os(os: Os, home: &Path, local_appdata: Option<&Path>) -> Option<EpicRoots>` (pure)
  - `pub fn EpicRoots::current() -> Option<EpicRoots>` (uses `dirs::home_dir`, `dirs::data_local_dir`)
  - `vault::detect_vault(roots: &EpicRoots) -> Option<PathBuf>`
  - `projects::discover(roots: &EpicRoots, extra: &[PathBuf]) -> Vec<UeProject>`

Values (from the spec):

| | settings | eglv2 | launcher_cfg_prefix | editor_cfg | default_vault |
|---|---|---|---|---|---|
| Windows | `local_appdata` | `local_appdata/com.epicgames.eglv2` | `Windows` | `WindowsEditor` | None |
| Mac | `home/Library/Application Support/Epic` | `home/Library/Application Support/com.epicgames.eglv2` | `Mac` | `MacEditor` | `/Users/Shared/UnrealEngine/Launcher/VaultCache` |
| Linux | `home/.config/Epic` | None | `Linux` | `LinuxEditor` | None |

`for_os(Windows, …, None)` returns None.

- [ ] **Step 1: Write failing tests** in `platform.rs`: `roots_for_each_os` asserts the table above (e.g. `for_os(Os::Mac, Path::new("/Users/u"), None).unwrap().settings == PathBuf::from("/Users/u/Library/Application Support/Epic")`, `editor_cfg == "LinuxEditor"` for Linux). In `vault.rs`: `detects_classic_vault_with_mac_roots` (tempdir as `settings`, ini at `EpicGamesLauncher/Saved/Config/Mac/GameUserSettings.ini` containing `VaultCacheLocation=/Vault`, expect `/Vault`); `default_vault_used_only_if_it_exists`; `mac_roots_missing_files_detect_nothing` (empty tempdir roots → None). In `projects.rs`: `discovers_linux_editor_recent_projects` (ini under `UnrealEngine/5.8/Saved/Config/LinuxEditor/EditorSettings.ini` pointing at a tempdir `.uproject`). Existing Windows tests are rewritten to build roots via `for_os(Os::Windows, …, Some(tempdir))`.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib` — Expected: compile errors (no `platform` module).
- [ ] **Step 3: Implement** `platform.rs` and switch `detect_vault`/`discover` and their three callers to `EpicRoots::current()`. `classic_vault` filters config dirs by `launcher_cfg_prefix` (today's `starts_with("Windows")`). `detect_vault` order: eglv2 → classic → `default_vault` if it is a directory.
- [ ] **Step 4: Run** the test command — Expected: all pass (60 + new).
- [ ] **Step 5: Commit** `feat: per-OS Epic and Unreal folder detection`.

### Task 2: Portable paths and case rules

**Files:**
- Modify: `src-tauri/src/download.rs:127-135` (`safe_join`) and its test `rejects_path_traversal`; `src-tauri/src/vault.rs` (`resolve_folder`); `src-tauri/src/projects.rs:42-44` (`key`)

**Interfaces:**
- Consumes: `platform::Os` (Task 1).
- Produces: `projects::key(p: &Path, os: Os) -> String` (lowercased only when `os == Os::Windows`; `discover` passes `roots.os`).

- [ ] **Step 1: Write failing tests:**
  - `safe_join_treats_backslash_as_separator`: `safe_join(root, "Content\\Sub\\a.uasset") == root.join("Content").join("Sub").join("a.uasset")`; `safe_join(root, "..\\evil")` is Err.
  - `rejects_path_traversal`: keep its cases; the absolute-path case uses `if cfg!(windows) { "C:/Windows/evil" } else { "/etc/evil" }`.
  - `resolve_folder_prefers_exact_case`: folders `Pack UE_5.7` and `pack UE_5.7`, title `pack` → `pack UE_5.7`.
  - `discover_keeps_case_distinct_projects_on_linux`: two recent entries `/p/Game/Game.uproject` and `/p/game/game.uproject` (both exist in a tempdir) with Linux roots → 2 projects; with Windows roots and the same differing-only-by-case entries → existing dedupe behavior (1 project) is kept by the existing Windows test.
- [ ] **Step 2: Run** the test command — Expected: the new tests FAIL.
- [ ] **Step 3: Implement**: `safe_join` replaces `\\` with `/` before checking components and joins component-wise; `resolve_folder` tries an exact file-name match before `eq_ignore_ascii_case`; `key` takes the OS.
- [ ] **Step 4: Run** the test command — Expected: all pass.
- [ ] **Step 5: Commit** `fix: portable manifest paths and case rules`.

### Task 3: Keychain on all OSes with a visible fallback

**Files:**
- Modify: `src-tauri/Cargo.toml` (keyring features), `src-tauri/src/auth.rs` (`SessionStore::save`, the three `state.session.save(..)` call sites), `src/api.ts` (`events.onAuthWarning`), `src/main.ts` (toast on warning)

**Interfaces:**
- Produces:
  - `SessionStore::save(&self, json: &str) -> Result<(), String>`
  - `pub fn persist_session(store: &dyn SessionStore, json: &str) -> Option<&'static str>`: `None` on success, otherwise the fallback copy (Global Constraints).
  - Tauri event `auth-warning` with that string as payload.

- [ ] **Step 1: Write failing tests** in `auth.rs`: `persist_session_reports_failure` (a test store whose `save` returns `Err`) → `Some("Couldn't save your sign-in to the system keychain, so you'll need to sign in again next time.")`; `persist_session_ok` → `None`.
- [ ] **Step 2: Run** the test command — Expected: compile error (`persist_session` missing).
- [ ] **Step 3: Implement**: keyring features `["windows-native", "apple-native", "sync-secret-service", "crypto-rust"]`; call sites use `persist_session` and emit `auth-warning` when `Some`; UI shows it with `toast`.
- [ ] **Step 4: Run** the test command and `npm run build` — Expected: tests pass; build succeeds; `cargo tree -i dbus --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-msvc` prints nothing (no Linux deps on Windows).
- [ ] **Step 5: Commit** `feat: system keychain on macOS and Linux, warn when it can't be saved`.

### Task 4: Packaging and GitHub Actions

**Files:**
- Modify: `src-tauri/tauri.conf.json` (`bundle.targets`, `bundle.macOS.signingIdentity`, `bundle.linux.deb.depends`)
- Create: `.github/workflows/ci.yml`, `.github/workflows/release.yml`

**Interfaces:**
- `bundle.targets`: `["nsis", "app", "dmg", "appimage", "deb"]`; `bundle.macOS.signingIdentity`: `"-"`.
- `ci.yml`: on push and pull_request; matrix `windows-latest`, `macos-latest`, `ubuntu-22.04`; steps: checkout, Node 20 + `npm ci`, Rust stable, Linux apt deps (`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libdbus-1-dev`), `npm run build`, `cargo test --manifest-path src-tauri/Cargo.toml --lib`, `cargo clippy … -D warnings`.
- `release.yml`: on push of tags `v*`; same matrix (macOS adds targets `aarch64-apple-darwin,x86_64-apple-darwin` and passes `--target universal-apple-darwin`); `tauri-apps/tauri-action@v0` with `tagName: ${{ github.ref_name }}`, `releaseName: ${{ github.ref_name }}`, `releaseDraft: true`; `permissions: contents: write`.

- [ ] **Step 1: Verify Windows packaging unchanged**: `npm run tauri build` on this PC — Expected: only the NSIS installer is produced, no error about macOS/Linux targets. If the bundler rejects foreign targets, keep `["nsis"]` in the config and pass `--bundles` per OS in `release.yml` instead (record the ruling).
- [ ] **Step 2: Push the branch** `feat/cross-platform` (check `git log --format='%an' main..HEAD` shows only `renatofrlopes` first) — Expected: `ci.yml` runs on all three OSes and passes. Failures are fixed in the task that owns the code (systematic-debugging), each with a commit.
- [ ] **Step 3: Commit** `ci: tests on three OSes and tag-triggered release builds`.

### Task 5: README

**Files:**
- Modify: `README.md`

- [ ] **Step 1:** Add "Platforms" (Windows, macOS universal, Linux x86_64), per-OS install notes (macOS: ad-hoc signed — right-click → Open, or `xattr -dr com.apple.quarantine "/Applications/Fab Multi-Downloader.app"`; Linux: AppImage `chmod +x`, needs WebKitGTK 4.1 and a Secret Service such as GNOME Keyring or KWallet to stay signed in), where data and the session live per OS, and "Releasing" (bump version in `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`; tag `vX.Y.Z`; push the tag; publish the draft). Mark `scripts/build-release.ps1` as Windows-only local builds.
- [ ] **Step 2:** Commit `docs: macOS and Linux`.
- [ ] **Step 3 (with the user):** merge to `main`, push, and when they want the first cross-platform release, bump to 0.2.0 and push tag `v0.2.0`; check the draft release has `.exe`, `.dmg`, `.AppImage`, `.deb` before publishing. Ask someone with a Mac and a Linux PC to try sign-in, VaultCache/project detection and one download.
