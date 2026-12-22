# MCP server: design

## Intent

AI agents working in Unreal through an Unreal MCP server can't reach the user's Fab library. Asset Atlas
already lists, downloads and copies those assets, so it gets its own MCP server. An agent finds an asset
here, has it added to the project here, then places it with the Unreal MCP server.

## Goals

- Any MCP client can search what the user owns on Fab and the free libraries (Poly Haven, ambientCG),
  download it, and add it to a project.
- The user sees everything an agent does in the normal downloads panel, and can cancel it.
- An add's result says where the asset is, in terms the Unreal MCP server can use.

## Non-goals (version 1)

- Fab store search, free picks and claiming. Owner's decision: version 1 is the user's own library.
- Running without the app. The bridge (phase 4) can start it.

## Never available to agents

Sign-in codes or tokens, signing out, changing folders or settings, "Claim all", overwriting differing
project files, deleting anything, buying.

## Approach

The server runs **inside the app**: streamable HTTP on `127.0.0.1` with a bearer token, using `rmcp`
(the official Rust SDK). A small `asset-atlas-mcp` program bridges stdio for clients that only launch
commands.

The server keeps no MCP sessions, so clients carry on after the app restarts. Port and token are in
`mcp.json` in the settings folder, readable only by the user; the bridge reads them there.

A separate headless server was rejected. It would hold its own Epic session (refresh tokens rotate, so
two holders can sign each other out), its own queue, and its own asset locks (which only work within one
process, so both could write one cache folder).

## Tools

| Tool | Does | Built on |
| --- | --- | --- |
| **Look** | | |
| `get_status` | Signed in, folders set, library and catalog age, which switches are on | `AppState`, no network |
| `search_assets` | One search over all sources; filters: source, kind, engine version, downloaded; paged | `search::rank`, joined with the items (it returns only ids today) |
| `get_asset` | Description, versions, download size, license (free assets), thumbnail as an image | library cache, `sizes`, catalogs |
| `list_asset_files` | A Fab pack's files, before downloading it | `manifest::fetch_manifest` |
| `list_projects` | Unreal, Unity and Godot projects | `projects::list_projects` |
| `preview_add` | Version warning, download needed, conflicts | `check_add_to_project`, `check_free_add` |
| `get_jobs` | Job states; can wait up to 45 s for one to end (clients commonly give up at 60 s) | `jobs::JobBoard` |
| **Change** | | |
| `refresh_library` | Reload the Fab library and catalogs | `get_library`, `get_catalog` |
| `download_asset` | Queue a download | `start_downloads`, `start_free_download` |
| `add_to_project` | Download if needed, then copy | `start_add_to_project`, `start_free_add` |
| `verify_asset`, `repair_asset` | Check files, fetch bad ones again | `verify`, `repair_asset` |
| `cancel_job` | Cancel a job an agent started | `DownloadManager::cancel` |

Fab adds return `/Game/...` paths (the files are `.uasset`). Free adds return file paths to import.

## Rules

- Off by default. Two switches in the app: allow agents to look, allow agents to change things.
- With changes allowed, adding to a listed project needs no further prompt (owner's decision).
- Only projects in the app's list are accepted. `add::project_for` takes any valid path today, so the
  MCP layer checks against `list_projects` itself.
- Conflict policy is always `skip`; kept files are reported.
- A download over **10 GB** needs the user's approval in the app (owner's decision). The limit counts
  what one call would download, all its assets together. An unknown size also asks.
- Requests with a foreign `Origin` or `Host` header are refused, so web pages can't reach the server.
- Titles and descriptions are written by sellers. They're returned as data and labelled untrusted.
- Library refreshes and manifest reads are rate limited: Epic's APIs here are unofficial, and Fab's
  terms restrict automated access. The README caveat must cover agents before release.

## Phases (one pull request each)

1. **Groundwork:** job board, one running copy, keep the session when Epic can't be reached.
2. **Look tools:** server, token, settings switch, read-only tools.
3. **Change tools:** the rest, with the limits and approval above.
4. **Bridge and setup:** stdio bridge in every installer, client setup text, README.
5. **End to end** with a real Unreal project and the Unreal MCP server.

## Open points

- What the Unreal MCP server offers for importing free assets' textures and models. Check before
  settling what `add_to_project` returns for them (phase 3).
