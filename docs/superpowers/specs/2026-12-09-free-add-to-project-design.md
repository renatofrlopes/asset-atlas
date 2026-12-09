# Add free assets to Unreal, Unity and Godot projects: design

## Intent

Free assets (Poly Haven, ambientCG) are downloaded into the library folder, but getting them into a
game project is manual: find the folder, copy the right files, fix normal maps for the engine. This
adds **Add to project** to free-asset rows. It copies the asset's files into an Unreal, Unity or Godot
project, where the engine's own auto-import turns them into textures and meshes.

The owner chose **textures only**: the engines import the files as separate assets, and nobody builds a
material. A ready-made Unreal material would need Unreal's Python plugin (off by default in every
project) or a compiled plugin. That was considered and set aside.

## Goals

- **Add to project** on every free-asset row: in the Poly Haven and ambientCG tabs and in the All tab.
- The project picker lists **Unreal, Unity and Godot** projects, labeled with engine and version.
- Files land where each engine auto-imports them:
  - Unreal: `<project>/Content/AssetAtlas/<Library>/<asset id>/`
  - Unity: `<project>/Assets/AssetAtlas/<Library>/<asset id>/`
  - Godot: `<project>/assetatlas/<library>/<asset id>/` (`res://assetatlas/...`)
  - `<Library>` is the library folder name the app already uses (`PolyHaven`, `ambientCG`); Godot uses
    the lowercase key (`polyhaven`, `ambientcg`).
- **Normal maps match the engine:** DirectX style for Unreal, OpenGL style for Unity and Godot.
- Assets not yet downloaded are downloaded first, at the current free size, then copied, as Fab's Add to
  project does.
- **Which size is copied (my call, like Fab's choice of version):**
  - If the size the current setting resolves to is downloaded, copy that.
  - Otherwise, copy the downloaded size closest to it, preferring the larger one on a tie.
  - Download only when no size is downloaded.

## Non-goals

- Materials, prefabs or scenes in any engine.
- Changing project settings, enabling plugins, or writing any engine file other than the copied assets.
- Fab assets in Unity or Godot. Fab's Add to project stays Unreal-only, and its picker shows only Unreal
  projects.
- Blender: it has no project folder that auto-imports.

## Anti-goals

- **The library folder is never changed.** Normal flipping writes only into the project copy.
- **No surprise overwrites:** files that already exist get the same Overwrite / Skip choice as Fab
  copies.
- **The app's own files** (`.assetatlas.json`, `.assetatlas-incomplete`) never reach a project.

## Approaches

**Material handling.** The owner chose **textures only**. Two other ways were considered:
- Turn on Unreal's Python plugin per project and run an import script.
- Ship an Unreal plugin with the app.

Both were set aside: they're heavy, and the first changes project settings.

**Normal maps for Unity and Godot.** The owner chose **A**.

- **A. Flip the green channel while copying (chosen).** Exact: the two styles differ only in that
  channel. It works for every asset already downloaded, and downloads stay Unreal-sized. It costs an
  image library in the app and a few seconds of CPU per material (longer at 8K).
- **B. Download both normal maps.** The authors' exact files, but every material download gets one
  more texture, and existing downloads would need a top-up fetch before they could go to Unity or Godot.

## Design

### What gets copied

- Every file in the asset's size folder, recursively, except the app's marker files.
- `LICENSE.txt` is copied, so the credit line travels with the asset. Engines ignore `.txt` files.
- **Normal maps** (my calls, after checking what the app really downloads):
  - **Unreal wants DirectX normals; Unity and Godot want OpenGL normals.**
  - **When the download has the engine's style, copy it.** If it also has the other style (ambientCG
    ships `*_NormalDX.*` and `*_NormalGL.*`), leave the other one out.
  - **When the download has only the other style, flip it** by inverting the green channel. This applies
    to Poly Haven materials (`nor_dx` only), ambientCG downloads that happen to have one style, and Poly
    Haven models (their `textures/` hold an OpenGL normal, `*_nor_gl_*.exr`). Flipping works in both
    directions.
  - **Naming:**
    - Material textures are standalone files. The flipped file is renamed to match its new style
      (`nor_dx` ↔ `nor_gl`, `NormalDX` ↔ `NormalGL`).
    - Model textures are referenced by name from the model file (FBX/glTF). The flipped file keeps its
      original name, or the model would lose its texture.
  - **Formats:** PNG, JPG and EXR are decoded.
    - A flipped PNG or EXR is written in the same format.
    - A flipped JPG is written as PNG, so it isn't re-compressed, with the extension changed. This
      applies to material textures only; a model's JPG normal keeps its name and format, written at
      high JPEG quality.
  - **Anything else** is copied unchanged. The toast then says "1 normal map couldn't be converted for
    Unity", rather than stopping the copy.
- HDRIs (`.hdr`, `.exr`) and models (`.fbx`, `.gltf`/`.glb`, `.obj`, `.bin`) are copied unchanged.

### Projects

- **Unreal:** discovered as today.
- **Unity:**
  - Read from Unity Hub's project list. Each entry is a folder containing `Assets/` and
    `ProjectSettings/ProjectVersion.txt`; the version is the `m_EditorVersion` line.
- **Godot:**
  - Read from the Godot editor's project list. Each entry is a folder containing `project.godot`; the
    version is the `config/features` engine version in `project.godot`, if present.
- **Adding projects by hand:** "Add a project…" accepts a `.uproject` file, a Unity project folder, or a
  Godot `project.godot` / project folder.
  - Projects added by hand are remembered in config's existing `extraProjects` path list.
  - The engine is told from the path: a `.uproject` file is Unreal; a folder with `project.godot` is
    Godot; a folder with `ProjectSettings/ProjectVersion.txt` is Unity.
  - The config format doesn't change (my call). Older app versions skip entries that aren't `.uproject`
    files.
- A listed project whose folder is gone is left out, as for Unreal.
- The picker shows engine and version on each row, e.g. "MyGame — Unity 6000.0.23f1". It's sorted by
  last opened where the engine records it, then by name.

### Flow

1. Click **Add to project** on a free row, then pick a project.
2. If the asset isn't downloaded at the current size:
   - It's downloaded first, then copied, and both jobs show in the download panel.
   - If no library folder is set yet, the app asks for one first, as Download does.
3. If some files already exist in the destination, ask **Overwrite** / **Skip** (same dialog as Fab).
4. The copy runs as a job in the download panel ("Bricks 076 (2K) → MyGame").
5. When it's done, show a toast whose text depends on the engine:
   - Unreal: "Added to MyGame. Unreal will offer to import it, now if it's open, otherwise at its next
     start."
   - Unity / Godot: "Added to MyGame. It's imported when you switch back to the editor."

### Unreal's side (verified)

UE 5.8 defaults were read from the installed engine:
- `bMonitorContentDirectories`, `bAutoCreateAssets` and `bDetectChangesOnStartup` are true.
- `bPromptBeforeAutoImporting` is true.

So Unreal shows an **Import** notification for new files, including files copied while it was closed.
If a user once picked "Don't Import" with "Don't ask again", monitoring is off and they'd import by hand.
The toast doesn't try to detect this.

## Testing

- Rust unit tests:
  - destination path per engine and library;
  - which files are copied per engine (marker files excluded; ambientCG keeps only the matching normal;
    Poly Haven normal renamed and flipped for Unity/Godot, unchanged for Unreal);
  - green-channel flip for PNG (8- and 16-bit), JPG (written as PNG) and EXR (green = 1 − green):
    red, blue and alpha unchanged;
  - normal choice per engine: both styles present; only the other style; a model texture keeping its
    name;
  - size choice (setting's size, closest downloaded, none downloaded);
  - Unity Hub and Godot project-list parsing from sample files;
  - `ProjectVersion.txt` and `project.godot` version parsing;
  - "Add a project…" accepting each project kind and rejecting other paths.
- End to end in the dev app, using scratch Unreal, Unity and Godot project folders (empty, with the
  marker files each engine needs):
  - an Add from a free tab and from the All tab;
  - the download-then-copy path;
  - the Overwrite / Skip prompt;
  - the files on disk (the flipped normal compared with Poly Haven's own `nor_gl` for one asset);
  - one Poly Haven model into Unreal (the model's normal flipped and still named as the model expects).

## Left to the builder

- Which image crate is used (e.g. `image` with only the PNG, JPEG and EXR features).
- Where Unity Hub and Godot keep their project lists on Windows, macOS and Linux. Verify each against the
  real files; on Windows they are under `%APPDATA%\UnityHub\` and `%APPDATA%\Godot\`.
- How the copy job reuses the existing copy machinery (`copy.rs`) and queue.
- Whether flipping happens during the copy or into a temporary file first.
