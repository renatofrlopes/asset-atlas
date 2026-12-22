# Asset Atlas

*Formerly Fab Multi-Downloader.*

**A Fab downloader for Unreal Engine.** Search your whole [Fab](https://www.fab.com) library, bulk-download
assets into the Epic Games Launcher's VaultCache, verify them, and add them to your Unreal Engine 5
projects, on Windows, macOS and Linux. It also browses and downloads free CC0 textures, HDRIs and models
from [Poly Haven](https://polyhaven.com) and [ambientCG](https://ambientcg.com). It works like the launcher's
Fab tab, with some additions:

![Asset Atlas showing a Fab library with sizes, engine versions, and Download / Add to project buttons](docs/screenshot.png)

<details>
<summary>Light theme (follows the system setting)</summary>

![The same library view in the light theme](docs/screenshot-light.png)

</details>

<details>
<summary>Free libraries: the Poly Haven tab</summary>

![The Poly Haven tab listing free CC0 HDRIs with type, license and Download buttons](docs/screenshot-polyhaven.png)

</details>

- **List and search** every title in your Fab library. Filter by Downloaded, Incomplete or Missing.
- **See what's already in your VaultCache.** ✔ means downloaded and ◐ means a download was interrupted. The app
  reads the VaultCache location from the Epic Games Launcher (new and classic), or you can pick a folder yourself.
- **Download several titles at once.** You choose how many assets run at a time (1–8), and each asset
  downloads 16 chunks in parallel. Every chunk and file is checked with SHA1. An interrupted download
  resumes and skips files that are already correct.
- **Verify** a downloaded title against Epic's manifest (missing, wrong-size or corrupt files), then
  **Repair** only the bad files.
- **Add to project.** Copies an asset from the VaultCache into one of your Unreal projects (projects are
  detected automatically, or you can browse for a `.uproject`). It warns when the engine versions don't
  match and never overwrites differing files without asking.
- **Size** of each title, fetched lazily from its manifest and cached.
- **Light and dark themes**, following your system's light/dark setting.
- **Free libraries: Poly Haven and ambientCG tabs.** Browse each library's whole catalog without an Epic
  sign-in, search it, and filter by type and license (commercial-use licenses by default). Downloads go
  to a library folder you pick, at the size you choose (1K–8K; the largest available size below it if
  needed), as PNG maps with DirectX normals, FBX models or `.hdr` HDRIs. Each download gets a
  `LICENSE.txt` with a ready-to-paste credit line, and resumes if interrupted.
- **Add free assets to Unreal, Unity or Godot projects,** with normal maps converted for each engine
  (DirectX for Unreal, OpenGL for Unity and Godot). Files go to `Content/AssetAtlas/…` (Unreal),
  `Assets/AssetAtlas/…` (Unity) or `assetatlas/…` (Godot), where the editor imports them as textures and
  meshes. Assets not downloaded yet are downloaded first.
- **Search everything at once (All tab).** One search across your Fab library, Poly Haven and ambientCG,
  matching titles, categories and tags (and Fab descriptions, ranked lower). Your Fab assets come first,
  then the free ones, each with its usual Download and Add to project buttons. Works from the saved
  library while signed out.
- **Automatic updates.** At startup the app checks GitHub for a newer version and offers to install it
  (from v0.2.1 on; the Linux `.deb` updates through your package manager instead).

Downloads land in the same `<Title> UE_<version>\Content\…` layout the launcher uses, so the
launcher and Unreal see them as normal VaultCache entries.

## Important caveat

This app uses **unofficial Epic Games / Fab APIs** (the same ones the launcher and
[egs-api](https://github.com/AchetaGames/egs-api-rs) / Epic Asset Manager use). It signs in with the
launcher's public client ID. Epic can change or block these at any time, and using them may be against
Epic's terms. Use at your own risk.

The **Fab store** search and claiming free listings use fab.com's own website from inside the app (a
hidden fab.com page), which isn't an official API either. The app says so the first time you turn it on.
It claims listings 2 seconds apart and stops if fab.com starts limiting requests.

Fab sometimes blocks manifest requests with a Cloudflare 403. The app retries with backoff and then
shows *"Fab refused the manifest request (403). Try again later."* Chunk downloads themselves are not
affected.

## Install

Download the installer for your system from [Releases](../../releases). The `.app.tar.gz`, `.sig` and
`latest.json` files there are used by automatic updates; you don't need them.

| System | File | Notes |
| --- | --- | --- |
| Windows 10/11 (x64) | `…_x64-setup.exe` | Not code-signed: SmartScreen warns, choose **More info → Run anyway**. |
| macOS 11+ (Intel and Apple Silicon) | `…_universal.dmg` | Not notarized by Apple. Drag the app to Applications, then right-click it → **Open** the first time. If macOS says the app is damaged, run `xattr -dr com.apple.quarantine "/Applications/Asset Atlas.app"`. |
| Linux x86_64 | `….AppImage` or `….deb` | AppImage: `chmod +x` it and run. Needs WebKitGTK 4.1 (present on current GNOME/KDE desktops). To stay signed in between launches you need a Secret Service keyring such as GNOME Keyring or KWallet; without one the app works but asks you to sign in each time. |

Unreal projects are found automatically from the Unreal Editor's recent-projects list on every system.
The VaultCache is found from the Epic launcher's settings on Windows and macOS (the macOS locations are
untested so far). Linux has no Epic launcher, so pick your VaultCache folder with **Change** the first time.

## Using it

1. **Sign in with Epic.** A login window opens, and the app captures the authorization code automatically.
   If that window doesn't work, open
   `https://www.epicgames.com/id/api/redirect?clientId=34a02cf8f4414e29b15921876da36f9a&responseType=code`
   in your browser while signed in and paste the `authorizationCode` value into the app.
2. Check the **VaultCache** path at the top, and use **Change** if it's wrong.
3. Search, tick titles, then click **Download selected** or **Add selected to project**.
4. For free assets, open the **Poly Haven** or **ambientCG** tab and click **Download** on a row. The first
   download asks for a library folder.
5. To find assets for a theme across every source, open the **All** tab and type, e.g. "medieval".
6. To put a free asset in a game project, click **Add to project** on its row and pick an Unreal, Unity or
   Godot project (projects are found from Unreal's, Unity Hub's and Godot's recent lists, or browse for
   one). Unreal asks before importing; Unity and Godot import when you switch back to the editor.
7. To find Fab store listings, turn on **Fab store** in the All tab. It shows free and paid Unreal Engine
   listings you don't own yet; **Free only** hides the paid ones. To claim free ones, sign in to fab.com
   in the window the app opens (with the same Epic account), then click **Claim** on a row, or
   **Claim all free results** for every free result of the search (up to 500). Claims run in the
   downloads panel; **Details** lists what happened to each listing.
8. **Free this period** (Fab tab) lists Fab's limited-time free listings, when they end and whether you
   have them. A badge counts the ones you don't have yet; the app checks at start and every 6 hours.
   Fab doesn't let apps claim these, so **Open on fab.com** and claim them there.

### AI agents

**Agents** (top right) lets AI agents on your computer use your library over
[MCP](https://modelcontextprotocol.io), for example next to an Unreal MCP server. It's off until you
switch it on.

To connect an agent, open **Agents**, switch it on and copy the settings shown there:

| Agent | Where the settings go |
| --- | --- |
| Claude Code | run the **Claude Code command** from the dialog |
| Claude Desktop | **Settings > Developer > Edit Config**, then restart it |
| Codex | run the same command with `codex mcp add asset-atlas` instead of `claude mcp add --scope user asset-atlas` |
| VS Code | `.vscode/mcp.json`, with `servers` instead of `mcpServers` |
| Others | their MCP settings file; most take the text from the dialog as it is |

The agent opens Asset Atlas when it needs it. If you close the app while an agent is using it, it stays closed
until you open it again. If you move the app (or its AppImage), copy the settings again. **Connect by address**
is for agents that only take a web address; Asset Atlas has to be open for those.

If the Windows version of Claude Desktop doesn't show Asset Atlas after a restart, it may be reading another
settings file than the one **Edit Config** opens. Use
`%LOCALAPPDATA%\Packages\Claude_pzs8sxrjxfjjc\LocalCache\Roaming\Claude\claude_desktop_config.json` instead.

Agents can search your Fab library and the free libraries, see an asset's details, picture and files, list
your projects, check what adding an asset would do, and follow downloads. What an agent reads goes to
whichever AI service runs it.

A second switch lets them download assets, add them to projects in the app's list, refresh the lists, and
check and repair downloads. Files in a project that differ are never replaced, and a request that downloads
more than 10 GB (or an unknown amount) asks you first. Their jobs show in the downloads panel, where you can
cancel them; agents can only cancel their own. They can't delete, buy or claim anything, search the Fab
store, change settings, or see your sign-in.

**With Unreal's own MCP server.** Unreal Engine 5.9 comes with one (the experimental **Unreal MCP** plugin), and
an agent connected to both can do the whole job: find an asset, add it to your project, import it and place it in
a level. To start it, turn on auto-start in the editor's settings under **Model Context Protocol**, or run
`ModelContextProtocol.StartServer` in the editor's console. It listens on `http://127.0.0.1:8000/mcp` unless you
change the port.

- Fab packs need no import. They show up under `/Game/...` once they're added.
- Free models and textures are plain files, which the agent imports with the server's `ImportFile` tools for static
  meshes and textures. If the editor offers to import them too, decline and let the agent do it.
- Importing a model can leave out some of its textures, colour and transparency for example. Ask the agent to check
  the materials and connect what's missing.
- Normal maps are already converted for Unreal, even when the file name still says `gl`.

Other Unreal MCP servers work too if they can import textures and models from a file path.

Listing the files of a pack you haven't downloaded asks Fab through the unofficial API
described above, at most 10 times a minute.

## Where things are stored

| What | Where |
| --- | --- |
| Epic session (refresh token only) | System keychain (Windows Credential Manager, macOS Keychain, Linux Secret Service), entry `fab-multi-downloader` / `epic-session` |
| Settings (`config.json`), library cache, download index, size cache | Windows `%APPDATA%\fab-multi-downloader\`, macOS `~/Library/Application Support/fab-multi-downloader/`, Linux `~/.local/share/fab-multi-downloader/` |
| Downloads | your VaultCache folder |
| Interrupted download marker | `.fabmd-incomplete` inside the asset folder, plus `*.part` files |
| Free-library downloads | your library folder, as `<Library>/<asset id>/<size>/` with `LICENSE.txt`; `.assetatlas.json` marks a finished size, `.assetatlas-incomplete` an unfinished one |
| Free-library catalogs (refreshed daily) | `catalogs/` in the settings folder above |
| fab.com sign-in (cookies of the hidden fab.com page) | `fab-web/` in the settings folder above |
| Agent access: port and token | `mcp.json` in the settings folder above (readable only by you on macOS and Linux) |
| Last free-picks check | `fab-picks.json` in the settings folder above |

## Building

Requirements: Rust (stable), Node 20+, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)
for your system (Windows: Visual Studio C++ Build Tools and WebView2; macOS: Xcode command line tools;
Linux: WebKitGTK 4.1 and `libdbus-1-dev`).

```powershell
npm install
npm run tauri dev      # run in development
npm run tauri build    # installers for this system in src-tauri/target/release/bundle/
.\scripts\build-release.ps1   # Windows only: local build without your user folder paths
cargo test --manifest-path src-tauri/Cargo.toml --lib   # backend tests
```

## Releasing

1. Bump the version in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`.
2. Commit, then tag and push: `git tag v0.2.0 && git push origin main v0.2.0`.
3. GitHub Actions (`.github/workflows/release.yml`) builds the Windows, macOS and Linux installers on
   GitHub's machines, signs the update packages, and attaches everything to a **draft** release.
   Check it and click **Publish**; installed copies see the update from then on.

Update packages are signed with a private key kept in the repository secrets
`TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; the matching public key is in
`src-tauri/tauri.conf.json`. Keep a backup of the key: if it's lost, installed copies can no longer update
and users have to reinstall by hand.

Every push also runs the tests on all three systems (`.github/workflows/ci.yml`).

## Layout

```
src/                 UI (TypeScript, no framework)
src-tauri/src/
  auth.rs            Epic login window, session storage
  library.rs         Fab library + local state (✔ / ◐)
  vault.rs           VaultCache detection and folder scan
  manifest.rs        Fab manifest fetch with retries
  download.rs        parallel chunk downloader, queue, resume/cancel
  verify.rs          manifest-based verification
  sizes.rs           cached asset sizes
  platform.rs        where Epic/Unreal keep their files on each OS
  projects.rs        Unreal, Unity and Godot project discovery
  copy.rs, add.rs    "Add to project" (Fab)
  freecopy.rs        "Add to project" for free assets, per engine
  normals.rs         DirectX <-> OpenGL normal-map conversion
  search.rs          combined search (All tab): matching and ranking
  sources/           free libraries: Poly Haven and ambientCG catalogs, downloads, library folder
  jobs.rs            latest state of every queue job
  mcp/               MCP server for AI agents: server and token, tools, queries
  fabweb/            Fab store: hidden fab.com page and its request bridge, search, claiming
docs/superpowers/    design specs and implementation plans
```

## Credits

Free assets are [Powered by Poly Haven](https://polyhaven.com) and come from
[ambientCG.com](https://ambientcg.com), both CC0. Please consider supporting them.

## License

[MIT](LICENSE). Not affiliated with or endorsed by Epic Games. Fab, Unreal Engine and Epic Games are
trademarks of Epic Games, Inc.
