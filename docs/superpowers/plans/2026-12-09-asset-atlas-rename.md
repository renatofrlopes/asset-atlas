# Asset Atlas Rename Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship v0.3.0 as "Asset Atlas": a new name everywhere users see it, with existing installs, settings, sign-in and automatic updates carrying over.

**Architecture:** Change only user-facing names and the repo name. The internal identifier, data folder, keychain entry, binary and crate names, and the updater key stay as they are. Two real-world checks gate the release: a Windows install-over test and the GitHub redirect for the old update URL.

**Tech Stack:** Tauri v2 (NSIS on Windows), GitHub (`gh`), GitHub Actions release workflow.

**Spec:** `docs/superpowers/specs/2026-12-09-free-libraries-design.md` (section "Rename", and "Owner decisions")

## Global Constraints

- User-facing name: `Asset Atlas`. Repo: `renatofrlopes/asset-atlas`.
- **Unchanged** (verbatim from the spec):
  - bundle `identifier` (`com.renatofrlopes.fabmultidownloader`)
  - app data folder `fab-multi-downloader`
  - keychain entry `fab-multi-downloader` / `epic-session`
  - updater signing key and `pubkey`
- **Also unchanged** (executor's scope note, not in the spec):
  - Cargo package and lib names
  - `package.json` name
  - binary name
  - `scripts/build-release.ps1` remap label
- Commits authored `renatofrlopes <22158424+renatofrlopes@users.noreply.github.com>` with only the `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` trailer (no session link). Check `git log --format='%an'` before every push.
- The owner approved: renaming the repo with `gh`, and running the install-over test on this PC.

## Review Focus

1. **A copy still on v0.2.1 checks for updates after the rename.** Its built-in update address is the old repo URL. It must reach the v0.3.0 `latest.json` through the redirect and update in place. Task 2 Step 2 pins the redirect check, and Task 2 Step 7 checks the update address after publishing.
2. **Installing v0.3.0 over v0.2.1 on Windows.** It must leave one app, not two: one uninstall entry, one Start-menu entry. Task 1 Step 4 pins this.
3. **Settings and Epic sign-in after the update.** The VaultCache path, extra projects and saved session must still be there. Task 1 Step 5 pins this.
4. **Links in README and release notes.** They point at the new repo name. Task 2 Step 4 pins this.
5. **Rolling back if the redirect fails.** The repo gets its old name back, and the updater endpoint is left alone. Task 2 Step 2 pins this.

---

### Task 1: User-facing name, verified by an install-over test

**Files:**
- Modify: `src-tauri/tauri.conf.json` (`productName`, `app.windows[0].title`)
- Modify: `index.html` (`<title>`)
- Modify: `src/main.ts:436` (login `h1`)
- Modify: `src-tauri/src/download.rs:219` (marker text: "…(Asset Atlas).")
- Modify: `README.md` (title and first paragraph: "Asset Atlas", keeping "Fab downloader for Unreal Engine" wording in the intro; add the line "Formerly Fab Multi-Downloader.")

**Interfaces:**
- Consumes: nothing.
- Produces: an NSIS installer named `Asset Atlas_<version>_x64-setup.exe`.

- [ ] **Step 1: Make the name changes above.** Set `productName` and the window title to `Asset Atlas`, and keep the version `0.2.1` for the test build.
- [ ] **Step 2: Build.** Run `npm run tauri build` in PowerShell (PATH fix from the repo notes). Expected: `bundle\nsis\Asset Atlas_0.2.1_x64-setup.exe`.
- [ ] **Step 3: Install v0.2.1 from the release.** Download `Fab.Multi-Downloader_0.2.1_x64-setup.exe` from the v0.2.1 release into the scratchpad and run it with `/S` (silent). Expected: an uninstall entry named "Fab Multi-Downloader" under `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall`, and the app folder under `%LOCALAPPDATA%`.
- [ ] **Step 4: Install the new build over it.** Run the Step 2 installer with `/S`. List the uninstall entries and `%LOCALAPPDATA%` folders again. Expected: one entry (Asset Atlas) and one app folder.
  - **If two are listed (side by side):** first uninstall the leftover old copy, using its own uninstaller with `/S`.
  - Then apply the spec's fallback: set `productName` back to `Fab Multi-Downloader`, keep the window title `Asset Atlas`, rebuild, and repeat Steps 3–4.
  - Record the outcome as a ledger ruling.
- [ ] **Step 5: Check carry-over.**
  - Confirm `%APPDATA%\fab-multi-downloader\config.json` is unchanged; compare its hash before Step 3 and after Step 4.
  - Confirm the keychain entry still exists, with `cmdkey /list` or the Windows Credential Manager listing. Check only that the entry exists; never read the secret.
  - Launch the installed app for 8 s. Expected: it runs, and its window title is "Asset Atlas".
- [ ] **Step 6: Leave the PC clean.** Uninstall anything that wasn't installed before Step 3, using its own uninstaller with `/S`.
- [ ] **Step 7: Run checks.** `npm run build` builds, and `cargo test --manifest-path src-tauri/Cargo.toml --lib` passes.
- [ ] **Step 8: Commit.** Message: `feat: rename the app to Asset Atlas`.

### Task 2: Repo rename, update address, v0.3.0 release

**Files:**
- Modify: `src-tauri/tauri.conf.json` (`plugins.updater.endpoints[0]` → `https://github.com/renatofrlopes/asset-atlas/releases/latest/download/latest.json`)
- Modify: `README.md` (any `fab-multi-downloader` GitHub links)
- Modify: version `0.3.0` in `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and both lockfiles
- Run: `gh repo edit` / `gh repo rename`, `git remote set-url`

**Interfaces:**
- Consumes: Task 1's name changes.
- Produces: repo `renatofrlopes/asset-atlas`, and a v0.3.0 draft release whose `latest.json` lists every platform.

- [ ] **Step 1: Rename the repo.** Run `gh repo rename asset-atlas --repo renatofrlopes/fab-multi-downloader --yes`, then `git remote set-url origin https://github.com/renatofrlopes/asset-atlas.git`.
- [ ] **Step 2: Check the redirect** (this check gates the rest).
  - Run `curl -sL https://github.com/renatofrlopes/fab-multi-downloader/releases/latest/download/latest.json`. Expected: JSON whose `version` is `0.2.1`, served via the redirect.
  - Also run `curl -sIL` on the old URL of a v0.2.1 asset. Expected: final status 200.
  - **If either fails:** rename the repo back to `fab-multi-downloader`, reset the remote, write a ledger ruling, and stop this task. The Task 1 changes still ship as v0.3.0, with the endpoint unchanged.
- [ ] **Step 3: Point the updater endpoint at the new URL.**
- [ ] **Step 4: Fix README links.** Run `grep -rn "fab-multi-downloader" README.md docs/*.md .github`. Expected: none left that are GitHub URLs. Internal names, like the data folder, stay.
- [ ] **Step 5: Bump to 0.3.0.** Update the lockfiles (`cargo update -p fab-multi-downloader`, `npm install --package-lock-only`). Then run `cargo test --lib` and `npm run build`. Expected: green.
- [ ] **Step 6: Commit, push, tag.**
  - Commit `release: v0.3.0 (Asset Atlas)`.
  - Check authors, then push `main` and tag `v0.3.0`.
  - Wait for the Release workflow. Expected: all 5 jobs succeed, with `check-updater` green.
  - The owner publishes the draft.
- [ ] **Step 7: After the owner publishes, check the old update address.** Run `curl -sL` on the OLD-name `…/fab-multi-downloader/releases/latest/download/latest.json`. Expected: `version` `0.3.0`, and asset URLs under `asset-atlas`.
- [ ] **Step 8: Update the repo description and the social preview text, if they mention the old name.**
  - Use `gh repo edit --description`, keeping the Fab and Unreal keywords.
  - Re-render `docs/social-preview.png` with the title "Asset Atlas".
  - Remind the owner to upload the new image in Settings.
