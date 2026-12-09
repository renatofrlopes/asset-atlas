# Fab Multi-Downloader

A Windows desktop app for your [Fab](https://www.fab.com) library. It works like the Epic launcher's
Fab tab, with some additions:

![Fab Multi-Downloader showing a Fab library with sizes, engine versions, and Download / Add to project buttons](docs/screenshot.png)

<details>
<summary>Light theme (follows the Windows app mode)</summary>

![The same library view in the light theme](docs/screenshot-light.png)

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
- **Light and dark themes**, following the Windows "Choose your app mode" setting.

Downloads land in the same `<Title> UE_<version>\Content\…` layout the launcher uses, so the
launcher and Unreal see them as normal VaultCache entries.

## Important caveat

This app uses **unofficial Epic Games / Fab APIs** (the same ones the launcher and
[egs-api](https://github.com/AchetaGames/egs-api-rs) / Epic Asset Manager use). It signs in with the
launcher's public client ID. Epic can change or block these at any time, and using them may be against
Epic's terms. Use at your own risk.

Fab sometimes blocks manifest requests with a Cloudflare 403. The app retries with backoff and then
shows *"Fab refused the manifest request (403). Try again later."* Chunk downloads themselves are not
affected.

## Using it

1. **Sign in with Epic.** A login window opens, and the app captures the authorization code automatically.
   If that window doesn't work, open
   `https://www.epicgames.com/id/api/redirect?clientId=34a02cf8f4414e29b15921876da36f9a&responseType=code`
   in your browser while signed in and paste the `authorizationCode` value into the app.
2. Check the **VaultCache** path at the top, and use **Change** if it's wrong.
3. Search, tick titles, then click **Download selected** or **Add selected to project**.

## Where things are stored

| What | Where |
| --- | --- |
| Epic session (refresh token only) | Windows Credential Manager, entry `fab-multi-downloader` / `epic-session` |
| Settings (`config.json`), library cache, download index, size cache | `%APPDATA%\fab-multi-downloader\` |
| Downloads | your VaultCache folder |
| Interrupted download marker | `.fabmd-incomplete` inside the asset folder, plus `*.part` files |

## Building

Requirements: Rust (stable, MSVC), Visual Studio C++ Build Tools, Node 20+, and WebView2 (included with Windows 11).

```powershell
npm install
npm run tauri dev      # run in development
npm run tauri build    # installer in src-tauri\target\release\bundle\nsis\
.\scripts\build-release.ps1   # same, without embedding your user folder paths (use for releases)
cargo test --manifest-path src-tauri/Cargo.toml --lib   # backend tests
```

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
  projects.rs        Unreal project discovery
  copy.rs, add.rs    "Add to project"
docs/superpowers/    design specs and implementation plans
```

## License

[MIT](LICENSE). Not affiliated with or endorsed by Epic Games. Fab, Unreal Engine and Epic Games are
trademarks of Epic Games, Inc.
