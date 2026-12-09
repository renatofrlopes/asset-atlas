# Asset Atlas: free asset libraries — design

Date: 2026-12-09. Status: draft for approval.

## Intent

The app today is a Fab downloader. The owner wants it to become one place for every asset source they
use: first the big free libraries (Poly Haven, ambientCG, then Sketchfab), each in its own tab; later a
single search across Fab and all libraries by theme and art direction (project 2); later still, claiming
Fab's free listings from the app (project 3). Cosmos by Leartes waits on Leartes's answer about API use.

Because it's no longer only a Fab tool, the app is renamed **Asset Atlas**.

This document covers the rename and project 1 (free libraries). It must leave project 2 easy: every
library's catalog is stored locally in one shared shape, so a combined search can run over all of them.

## Goals

1. **Rename to Asset Atlas** without breaking existing installs.
2. **A tab per source:** `Fab` (today's screen, unchanged), `Poly Haven`, `ambientCG`.
3. Each free tab lists the library's whole catalog with thumbnail, title, type, categories/tags and
   license. It has search, type filter, and the Downloaded / Missing filters.
4. **Download** into one local library folder, using the existing queue (parallel limit, progress,
   cancel). Finished assets show ✔, interrupted ones ◐, and a retry resumes.
5. **Licenses:** each asset's license is shown, and a `LICENSE.txt` is saved with every download.
   Results are filtered to commercially publishable licenses by default.
6. A shared **sources layer**: adding a library later means one new module, not new UI.

## Non-goals (this project)

- **Option B, "Add to project" for free assets.** It comes after Unreal's auto-import behavior is
  confirmed (see Later).
- **The combined search** (project 2) and **claiming free Fab listings** (project 3).
- **Libraries without an official API:** Kenney, Quaternius, ShareTextures, cgbookcase, CGTrader free,
  TurboSquid free, Free3D, BlendSwap. Their terms or lack of an API rule out automated listing.
- **Cosmos**, until Leartes answers.
- **Building Unreal materials or importing into Unreal.** The app delivers source files only.

## Anti-goals (failure even if it "works")

- **Breaking what exists:** the Fab tab, saved settings, the saved Epic sign-in, or automatic updates
  stop working after the rename.
- **Leaning on the libraries:** re-downloading whole catalogs on every launch, unthrottled thumbnail
  storms, or a missing identifying User-Agent. Poly Haven and ambientCG are small teams. ambientCG is run
  by one person.
- **A download without license information** next to it.
- **A half-finished download that looks complete.**

## Constraints (from the libraries' official docs, checked 2026-12-09)

**Poly Haven** (`https://api.polyhaven.com`; ToS: github.com/Poly-Haven/Public-API/blob/master/ToS.md)
- Assets are CC0, and the API is free for commercial use.
- **Required:** a unique `User-Agent` identifying the app.
- **Required:** a visible "Powered by Poly Haven" credit wherever live API content is shown. It must not
  imply endorsement.
- `GET /assets?type=hdris|textures|models`: a dict keyed by asset id with `name`, `categories`, `tags`,
  `authors`, `type` (0 hdri, 1 texture, 2 model), `max_resolution`, `thumbnail_url`, and more. About 1 MB
  for all types.
- `GET /files/{id}`: a nested map.
  - Textures and models: map name (`Diffuse`, `nor_gl`, `nor_dx`, `Rough`, `AO`, `Displacement`, `arm`,
    `Metal`…; not a fixed list) → resolution (`1k`…`16k`) → format (`jpg`/`png`/`exr`) →
    `{url, size, md5}`.
  - Packaged formats (`fbx`, `gltf`, `blend`, `usd`): resolution → format →
    `{url, size, md5, include: {relative path: {url, size, md5}}}`. Each include goes at its relative path
    next to the main file.
  - HDRIs: `hdri` → resolution → `hdr`/`exr` → `{url, size, md5}`.
- Files are individual, not zipped.

**ambientCG** (API v3; v2 is frozen) `GET https://ambientcg.com/api/v3/assets`
- Parameters: `type`, `q`, `sort`, `limit` (≤500), `offset`, and `include=title,tags,type,thumbnails,downloads,…`.
- Paged with `nextPageHttp` (about 2,960 assets in total).
- Each `downloads[]` item is a zip with `{attributes, url, size}`. Use the URL as given, never build it.
  Attributes by type:
  - materials: `1K-JPG…8K-PNG`
  - HDRIs: `1K…16K`
  - models: `{LQ|SQ|HQ}-{1K|2K|4K}-{JPG|PNG}`
- Assets are CC0.
- No rate limit is published, but the docs ask apps to be gentle (it's a one-person service).

**Sketchfab** (Data API v3). Moved to a later phase; see Open question 1.
- Downloads need the user's account. Sketchfab's integration guidelines require per-user **OAuth 2.0
  through a registered app**. A personal API token works technically but goes against the guidelines.
- Signed download URLs expire after about 5 minutes. Licenses vary per model.
- Its future after the move to Fab is uncertain.

## Approaches considered

1. **Shared sources layer (chosen).** Each library is a module answering three things: its catalog, the
   files that make up an asset at a size, and its license. Catalogs are cached locally in one shape. All
   tabs share one table, filters, queue and ✔ marks. Project 2 builds on the cached catalogs.
2. **Separate code per library.** Quicker for two libraries, but the table, filters and downloads are
   repeated for each one, and project 2 would have to unify them anyway.
3. **The libraries' websites embedded in tabs, intercepting downloads.** Looks exactly like the sites,
   but there's no shared search or license filtering, and it breaks whenever a site changes.

The owner chose **1**.

## Decided

### Rename
- *(Author's call.)* The rename ships **first, as its own release (v0.3.0)**, before any library work, so
  its checks run on a small change.
- The User-Agent URL points at the new repo address only once the repo has been renamed.
- The user-facing name becomes "Asset Atlas" everywhere:
  - `productName` and window title
  - installer and bundle names
  - README title and intro (keep "Fab" in the description and topics, which still help search)
- The GitHub repo is renamed to `asset-atlas`.
- **Kept unchanged** so existing installs carry over:
  - the bundle `identifier`
  - the app data folder name (`fab-multi-downloader`)
  - the keychain entry (`fab-multi-downloader` / `epic-session`)
  - the updater signing key
- The updater endpoint becomes the new repo URL. Copies already installed still use the old URL, which
  GitHub redirects after a rename. **This must be verified** after the rename: the old
  `…/fab-multi-downloader/releases/latest/download/latest.json` URL must return the new file. If it
  doesn't, only the repo rename is held back: the repo goes back to its old name and the updater endpoint
  stays. The product name, window title and README still change.
- Windows installer: changing `productName` changes the default install folder and the Start-menu name.
  Installing the new version must replace the old one, not sit next to it. **This must be verified** in a
  Windows install-over test. If NSIS installs side by side, keep the old product name in the installer
  and change only the window title and README.

### Library folder
- **Setting:** "Free library folder" (`config.freeLibrary`). Until it's set, the first download asks for
  it.
- **Layout:** `<root>/<Library>/<asset-id>/<size>/`. For example
  `D:/FreeAssets/PolyHaven/rock_wall_08/2K/`.
- **Finished** asset: `.assetatlas.json` in the size folder, holding source, id, title, size, files, and
  license. It's written last, after every file has been verified.
- **Unfinished** asset: an `.assetatlas-incomplete` marker plus `*.part` files.
- **State:** ✔ / ◐ comes from scanning these markers, as the VaultCache scan does today.
  *(Author's call.)* The scan returns, per asset, the set of sizes on disk.
  - A row shows ✔ when **any** size is complete. The badge lists the sizes, e.g. "✔ 2K, 4K".
  - A row shows ◐ when a size is unfinished and none is complete.
  - The Downloaded and Missing filters use "any size complete".
  - Download first resolves the picked size. If an asset tops out at 4K and the picker says 8K, it
    resolves to 4K; if 4K is already complete, the button shows ✔ and nothing is queued.
  - The queue key and lock use the **resolved** size.
- **`LICENSE.txt`** in every size folder: library, asset title, author, license name and URL, and a
  ready-to-paste credit line.

### What gets downloaded (defaults chosen for Unreal; the owner works in Unreal)
- **Size:** chosen per tab from 1K / 2K / 4K / 8K. The default is 2K, and the last choice is remembered.
  If an asset lacks the size, the largest smaller size is used, and the folder is named after the size
  actually downloaded.
- **Poly Haven:**
  - Textures: the individual maps `Diffuse`, `nor_dx` (Unreal uses DirectX normals), `Rough`, `AO`,
    `Displacement`, plus `Metal` and `arm` when present, as **PNG**.
  - Models: **FBX** with its `include` files placed at their relative paths.
  - HDRIs: **.hdr**.
- **ambientCG:**
  - Materials: the `<size>-PNG` zip.
  - HDRIs: the `<size>` zip.
  - Models: the `SQ-<size>-PNG` zip, or the closest available.
  - Zips are extracted into the size folder, then deleted.
  - *(Author's call.)* ambientCG's other types (decal, atlas, plain-image, terrain, substance, brush,
    hdri-element) are listed under an **"Other"** type chip, so the whole catalog is browsable. Their
    download is the zip that best matches: the picked size, preferring PNG; otherwise the largest size not
    above the picked one; if the asset has no sizes (for example a single `.sbsar`), its only download.
    Poly Haven has only the three main types.
  - Extraction rejects entries whose paths escape the folder, using the same rules as today's
    `safe_join`.
- **Integrity:** Poly Haven files are checked against their `md5`. ambientCG has no hashes, so its zips
  are checked by size and by the zip opening cleanly.

### Catalogs
- Each library's catalog is cached at `<app data>/catalogs/<library>.json` with its fetch time.
- On opening a tab, the cache shows immediately. A background refresh runs only if the cache is older
  than 24 hours or the user clicks **Refresh**. If the network fails, the cache stays and the tab shows a
  quiet "Couldn't refresh" note.
- **Shared item shape** (what project 2 searches):
  `{ source, id, title, kind (material | hdri | model | decal | other), categories[], tags[],
  thumbnail, pageUrl, author, license {slug, label, url, commercial: bool, attribution: bool},
  sizes[] }`.
- All requests send `User-Agent: AssetAtlas/<version> (+https://github.com/renatofrlopes/asset-atlas)`.
- Thumbnails load lazily for visible rows only, two at a time, as Fab sizes do today.

### Downloads
- They reuse `DownloadManager` (the same parallel limit and cancel). The queue key is
  `<library>:<id>:<size>`, and the kind is `"free"`, so free downloads appear in the existing queue.
- Plain HTTP downloads into `.part` files, resumed with `Range` requests where the server allows it.
  Retries follow the same policy as manifest downloads.
- One download per asset-and-size at a time, using the existing per-key lock.

### UI
- **Tabs** above the toolbar: `Fab | Poly Haven | ambientCG`. The Fab tab is today's screen, unchanged.
  *(Author's call.)* The free tabs work **without an Epic sign-in**. The app shell (tab bar, update bar,
  download queue) always renders. Sign-in belongs to the Fab tab: signed out, the Fab tab shows today's
  login screen, and the free tabs work normally. The app opens on the last tab used.
- **Free-library tab:**
  - **Toolbar:** search box, type chips (All / Materials / HDRIs / Models, showing only the types that
    library has), All / Downloaded / Missing, size picker, license filter, Refresh.
  - **Rows:** thumbnail, title, type, categories, license badge, and a Download button (or ✔ / ◐).
    Clicking the title opens the asset's page in the browser.
  - **Header:** the folder path and Change, like the VaultCache row.
  - **Footer:** "Powered by Poly Haven" on the Poly Haven tab, with a link to polyhaven.com. ambientCG gets
    a similar courtesy credit.
- **License filter:** "Commercial use" by default, showing CC0 and CC BY. SA, ND, NC and Editorial are
  hidden by default and can be switched on. Poly Haven and ambientCG are all CC0, so this matters once
  Sketchfab arrives, but the filter is built now.
- **Search** matches title, tags and categories, case-insensitive, and every word must match.

## Later

- **Option B** ("Add to project" for free assets): copy the size folder into
  `<project>/Content/AssetAtlas/<Library>/<asset>/`. First verify that Unreal Editor's auto-import
  creates assets from files dropped into `Content` (Editor Preferences → Loading & Saving → Auto Reimport,
  "Auto Create Assets").
- **Sketchfab tab:** after Open question 1 is settled. It will need the license filter, attribution, and
  handling for 5-minute URLs and HTTP 429.
- **Project 2 (combined search)** and **project 3 (claim free Fab listings).**

## Left to the builder

- The module and file layout of the sources layer, and the exact trait shape.
- The zip crate choice, and the exact retry and backoff numbers within today's policy.
- Visual details of tabs, badges and chips, within the current style and both themes.
- How the tab state (search text, filters) is kept when switching tabs.

## Owner decisions (2026-12-09)

- **Rename checks:** the executor renames the GitHub repo with `gh` and runs the Windows install-over test
  on the owner's PC:
  1. Install v0.2.1.
  2. Install the new build over it.
  3. Confirm it replaced the old install.

  If the redirect check fails, the repo is renamed back.
- **Sketchfab:** waiting on the owner, who is looking into registering a Sketchfab OAuth app. Not part of
  this project's work.
