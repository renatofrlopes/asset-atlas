# Add to Project — Design (short)

Date: 2026-12-09 · Status: approved in conversation (approach 1, version handling B)

## Intent
Like the launcher's "Add to Project": copy an asset that is (or will be) in the VaultCache into a
chosen Unreal project. The VaultCache stays the master copy; nothing is skipped or moved.

## Goals
- "Add to project" per row and "Add selected to project" for several titles.
- Pick from detected projects, or browse to a `.uproject`; remembered.
- Copy the asset's `Content\...` into the project's `Content`, skipping identical files.
- If the chosen version isn't downloaded yet, download it to the cache first, then copy.
- Progress, cancel, and errors in the existing queue.

## Non-goals
Downloading straight into a project; hard links; tracking which projects contain which assets
(no per-project check marks).

## Anti-goals
- Silently overwriting a project file whose contents differ.
- Leaving half-written files under the project's real names.

## Approaches (picked: 1)
1. **App copies files itself (chosen)** — Rust copy job in the existing queue; reuses events,
   cancel and SHA1 helpers; skip identical by size+hash.
2. robocopy — fast but progress parsing is brittle; can't skip by hash; conflict prompt doesn't fit.
3. Hard links — editing in the editor would corrupt the cache master; same-volume only. Rejected.

## Decisions
- **Project discovery:** union of `RecentlyOpenedProjectFiles=(ProjectName="…",LastOpenTime=…)`
  from every `%LOCALAPPDATA%\UnrealEngine\<ver>\Saved\Config\WindowsEditor\EditorSettings.ini`,
  plus projects the user browsed to (stored in `config.json` `extraProjects`). Keep only existing
  `.uproject` files, dedupe by normalized path, newest `LastOpenTime` first (user-added ones with
  no time go after detected ones). Project engine version = `.uproject` JSON `EngineAssociation`
  when it looks like `5.7`; otherwise (source build GUID / missing) = unknown.
- **Version mismatch (user choice B):** copy what is in the cache after a warning.
  - asset older than project: "This asset is for UE {a} and the project is UE {p}. The editor will
    try to upgrade it on load — usually works, but it might not."
  - asset newer than project: "Unreal can't load assets saved by a newer engine. Copying UE {a}
    assets into a UE {p} project will most likely not work. Copy anyway?"
  - project version unknown: "Couldn't tell this project's engine version. Copy anyway?"
  - Which cache version is copied: the row's selected version if downloaded; else the downloaded
    version closest to the project's; if none downloaded, download the selected version first.
- **Conflicts (my call):** before copying, scan targets. If any existing project file differs
  (size or SHA1), ask once: Overwrite all / Skip existing / Cancel. Identical files are skipped.
- **Copy mechanics:** source = cache folder's `Content`, destination = `<project dir>\Content`.
  Copy each file to `<dest>.part` then rename; up to 4 files at once; progress bytes in the
  queue; cancel leaves only `.part` files (removed on next copy of that file). Source must not be
  incomplete (◐) — those are resumed first. `.fabmd-incomplete` and `*.part` in the source are
  never copied.
- **Queue:** copy jobs appear as "Copying to {Project}" with states queued / copying / done /
  failed / cancelled; keyed `copy:{assetId}:{projectPath}` so download and copy of the same asset
  can coexist; copy jobs share the asset concurrency setting.

## Left to the builder
Exact UI of the project picker (menu vs dialog), event payload shapes, how the warning/conflict
prompts are rendered (in-app dialog, not native).
