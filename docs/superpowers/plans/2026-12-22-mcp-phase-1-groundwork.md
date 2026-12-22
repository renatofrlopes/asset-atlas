# MCP phase 1: groundwork

**Spec:** `docs/superpowers/specs/2026-12-22-mcp-server-design.md`

**Goal:** what an in-app MCP server needs from the backend, each useful by itself.

## Changes

1. **Job board (`jobs.rs`).** `emit` also records each job's latest state in `AppState.jobs`. Ended jobs
   keep their byte counts; the last 200 are remembered. A crashed job is recorded as failed.
2. **"Queued" is reported before the job runs.** It was sent after the job started, so a job that ended
   at once could be left showing "Queued" for good. `enqueue_job` replaces the five copies of
   spawn-then-emit; `DownloadManager::spawn_after` gives the order.
3. **One running copy.** `tauri-plugin-single-instance`; a second launch focuses the open window.
4. **Keep the session when Epic can't be reached.** `auth_status` cleared the saved sign-in on any
   failure, a lost connection included. Now only a refusal from Epic (or an expired token) does. The
   login page offers **Try again**, and other actions say Epic couldn't be reached.

## Check by hand

- [ ] Start the app twice: the first window comes to the front, no second one opens (Linux checked; Windows and macOS to do).
- [ ] Start offline while signed in: "Couldn't reach Epic…" with **Try again**; reconnect, click it,
      and the library loads without signing in.
- [ ] Update from the previous version: the app restarts itself normally with one-copy mode on.
