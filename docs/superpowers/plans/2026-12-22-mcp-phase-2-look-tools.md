# MCP phase 2: look tools

**Spec:** `docs/superpowers/specs/2026-12-22-mcp-server-design.md`

**Goal:** an agent can connect and look around: nothing it can call changes anything.

## Changes

1. **Server (`mcp/mod.rs`).** `rmcp` over streamable HTTP at `127.0.0.1:48620/mcp`, without sessions.
   Every request needs the bearer token; foreign `Host` and any `Origin` are refused. The address stays
   the same between starts. If the port is taken at start the dialog says so; switching off and on picks
   another.
2. **Tools (`mcp/tools.rs`, `mcp/look.rs`).** `get_status`, `search_assets`, `get_asset`,
   `list_asset_files`, `list_projects`, `preview_add`, `get_jobs`, all marked read-only.
   - Projects must be in the app's list (`listed_project`).
   - A downloaded pack's files are read from disk. Others come from Fab: at most 10 reads a minute, a
     minute's pause after a 403, and the last 8 lists are kept.
3. **Switch (`src/agents.ts`).** The **Agents** button opens the switch, setup text and **New token**.
4. `check_adds` and `check_free` are the existing checks without the `AppHandle`, so tests can call them.

## Check by hand

- [ ] Signed in: `list_asset_files` and `preview_add` for a pack that isn't downloaded.
- [ ] Connect a real client with the text from the dialog (Windows and macOS).
- [ ] **Copy** works in the app on Windows and macOS.
