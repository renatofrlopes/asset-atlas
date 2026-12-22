# MCP phase 3: change tools

**Spec:** `docs/superpowers/specs/2026-12-22-mcp-server-design.md`

**Goal:** with the user's permission, an agent can get an asset into a project by itself.

## Changes

1. **Second switch.** `agentsChange` in the config, off by default. The change tools are always listed and
   say what to switch on when they aren't allowed.
2. **Planning (`mcp/plan.rs`).** `preview_add` and the change tools share it, so a preview shows what an add
   does. It picks a downloaded build if the project can load it, else the best build for the project.
3. **Change tools (`mcp/change.rs`).** `download_assets`, `add_to_project`, `refresh_library` (each source
   at most every 5 minutes), `verify_asset`, `repair_asset` (only what the last check found bad),
   `cancel_job` (only jobs an agent started).
4. **Approvals.** Over 10 GB or an unknown size becomes a request, at most 5 at a time. The app shows a
   dialog; anything but **Allow** declines it.
5. The queue is reached through the `Host` trait, so tests can stand in for the app.

## Check by hand

- [ ] Signed in: `download_assets` for a small pack, then `cancel_job` during a larger one.
- [ ] `add_to_project` for a pack that isn't downloaded; open the project in Unreal.
- [ ] A pack over 10 GB: the dialog appears, **Allow** starts it.
- [ ] `verify_asset` on a pack with a deleted file, then `repair_asset`.
- [ ] `refresh_library` with a new purchase.
