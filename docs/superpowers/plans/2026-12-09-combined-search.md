# Combined Search (stage 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add an **All** tab that searches the user's Fab library, Poly Haven and ambientCG at once, ranked, with each row's normal actions.

**Architecture:** Matching and ranking are a pure Rust module (`search.rs`) over a corpus built from the on-disk caches (`library.json`, `catalogs/<key>.json`). The corpus is kept in memory and rebuilt when a cache file's modified time changes. The `search_all` command returns ordered `{source, id, tier}` hits. The frontend's new `all.ts` maps hits to the items it loaded through the existing commands, and draws two tables (Fab group, free group) using the existing row builders from `main.ts` and `free.ts`.

The spec gives `LibraryItem` a plain-text description; this plan keeps the description in Rust only (search is the one user of it) and adds only `categories` to `LibraryItem`, for the row's subtitle.

**Tech Stack:** Tauri v2, Rust (egs-api 0.14, serde), TypeScript + Vite (no frontend test runner).

**Spec:** `docs/superpowers/specs/2026-12-09-combined-search-design.md`

## Global Constraints

- Tab bar: **All · Fab · Poly Haven · ambientCG**; `last_tab` accepts `"all"`; the app opens on the last tab.
- Order: group (Fab library, then free libraries), then tier (1 before 2), then title A to Z, case-insensitive. Poly Haven and ambientCG are interleaved inside the free group.
- Every query word must match (case-insensitive substring). Tier 1 = all words in strong fields; tier 2 = some word only in the Fab description.
- Strong fields: Fab title + category names; free title + id + categories + tags. Weak: Fab description with HTML tags, entities and URLs removed.
- Empty or whitespace-only query → no hits; the UI shows "Search N assets from Fab, Poly Haven and ambientCG".
- Fab rows are searchable while signed out (from the cached library); then their actions read "Sign in to download". No cached library → one line: "Sign in on the Fab tab to include your library".
- All tab: per-row actions only (no checkboxes, no bulk buttons); toggle chips per source (all on); Downloaded / Missing filter; count "N results".
- Copy: search placeholder "Search everything…"; group headings "YOUR FAB LIBRARY (n)" and "FREE LIBRARIES (n)"; a library that fails to load shows "Couldn't load Poly Haven" (or ambientCG).
- Commits: author `renatofrlopes <22158424+renatofrlopes@users.noreply.github.com>`, message trailer only `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Work on branch `feat/combined-search`.
- Never edit source files with PowerShell `Get-Content`/`Set-Content`; `npm run build` runs `scripts/check-encoding.mjs`.
- In Bash, build the frontend with `node node_modules/typescript/bin/tsc && node node_modules/vite/bin/vite.js build` (bash `npm` is broken by PATH quoting).

## Review Focus

1. Hyphenated or mixed-case queries ("sci-fi", "Post-Apocalyptic") must match categories like "Sci-Fi" and "Apocalyptic / Post-apocalyptic". Pinned in Task 1 (`hyphen_query_matches_category`).
2. Words that appear only inside a URL or HTML attribute in a Fab description ("youtube", "href", "bit") must not match. Pinned in Task 1 (`urls_and_tags_dont_match`).
3. A catalog refreshed in the background while the All tab is open must be searched on the next query, not the old memo. Pinned in Task 2 (`corpus_rebuilds_when_a_cache_changes`).
4. A hit whose item the frontend doesn't have (its copy of a catalog is older than Rust's) is skipped, not drawn as a broken row and not a crash. Task 3, `all.ts` mapping step.
5. Downloading from the All tab with no free-library folder set asks for the folder, the same as the free tabs. Checked end to end in Task 4.

---

### Task 1: Search core (`search.rs`)

**Files:**
- Create: `src-tauri/src/search.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod search;`)

**Interfaces:**
- Consumes: `egs_api::api::types::fab_library::FabLibrary` (fields `results[].asset_id`, `.title`, `.categories[].name: Option<String>`, `.description`), `crate::sources::{CatalogItem, LibraryId}` (`LibraryId::key()`).
- Produces:
  - `pub struct Doc { pub source: String, pub id: String, pub title: String, pub strong: String, pub weak: String }` (`strong`/`weak` already lowercased; `source` is `"fab"`, `"polyhaven"` or `"ambientcg"`).
  - `#[derive(Serialize)] #[serde(rename_all = "camelCase")] pub struct Hit { pub source: String, pub id: String, pub tier: u8 }`
  - `pub fn strip_html(s: &str) -> String`
  - `pub fn fab_docs(lib: &FabLibrary) -> Vec<Doc>` (id = `asset_id`)
  - `pub fn free_docs(lib: LibraryId, items: &[CatalogItem]) -> Vec<Doc>` (id = item id)
  - `pub fn rank(query: &str, docs: &[Doc], sources: &[String]) -> Vec<Hit>`

- [ ] **Step 1: Write the failing tests** in `search.rs` `mod tests`, with a helper `doc(source, id, title, strong, weak)`:

```rust
#[test] fn every_word_must_match() {
    let d = [doc("polyhaven","a","Medieval Wall","medieval wall stone",""),
             doc("polyhaven","b","Stone Floor","stone floor","")];
    let ids: Vec<_> = rank("stone wall", &d, &all()).into_iter().map(|h| h.id).collect();
    assert_eq!(ids, ["a"]);
}
#[test] fn strong_match_ranks_above_description_match() {
    let d = [doc("fab","x","Alpha Kit","alpha kit","medieval village"),
             doc("fab","y","Zeta Castle","zeta castle medieval","")];
    let h = rank("medieval", &d, &all());
    assert_eq!((h[0].id.as_str(), h[0].tier), ("y", 1));
    assert_eq!((h[1].id.as_str(), h[1].tier), ("x", 2));
}
#[test] fn fab_group_comes_before_free() {
    let d = [doc("polyhaven","p","Aardvark Rock","aardvark rock",""),
             doc("fab","f","Zebra Rock","zebra rock","")];
    let ids: Vec<_> = rank("rock", &d, &all()).into_iter().map(|h| h.id).collect();
    assert_eq!(ids, ["f", "p"]);
}
#[test] fn free_libraries_interleave_by_title() {
    let d = [doc("polyhaven","p1","Brick B","brick b",""), doc("ambientcg","a1","Brick A","brick a",""),
             doc("polyhaven","p2","Brick C","brick c","")];
    let ids: Vec<_> = rank("brick", &d, &all()).into_iter().map(|h| h.id).collect();
    assert_eq!(ids, ["a1", "p1", "p2"]);
}
#[test] fn empty_query_returns_nothing() {
    assert!(rank("   ", &[doc("fab","f","Rock","rock","")], &all()).is_empty());
}
#[test] fn source_toggle_excludes_a_source() {
    let d = [doc("fab","f","Rock","rock",""), doc("ambientcg","a","Rock","rock","")];
    let ids: Vec<_> = rank("rock", &d, &["ambientcg".into()]).into_iter().map(|h| h.id).collect();
    assert_eq!(ids, ["a"]);
}
#[test] fn hyphen_query_matches_category() {
    // fab_docs over a FabLibrary with one asset in category "Sci-Fi" and one in
    // "Apocalyptic / Post-apocalyptic": "sci-fi" finds the first, "post-apocalyptic" the second.
}
#[test] fn urls_and_tags_dont_match() {
    let s = strip_html(r#"<p><a href="https://www.youtube.com/watch?v=1">Trailer</a> A medieval town &amp; castle. See https://bit.ly/3F2</p>"#);
    assert!(s.contains("medieval town & castle"));
    for w in ["youtube", "href", "bit.ly", "<p>"] { assert!(!s.to_lowercase().contains(w), "{w}"); }
}
#[test] fn free_docs_put_tags_and_id_in_strong() {
    // free_docs(LibraryId::AmbientCg, &[item id "Bricks076", tags ["old"], categories ["Bricks"]]):
    // strong contains "bricks076", "old", "bricks"; weak is empty; source is "ambientcg".
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cd src-tauri && cargo test search::`
Expected: compile errors (items not defined).

- [ ] **Step 3: Implement the module.** `strip_html`: drop everything between `<` and `>`, decode `&amp; &lt; &gt; &quot; &#39; &nbsp;`, drop whitespace-separated tokens starting with `http://`, `https://` or `www.`, collapse whitespace, keep at most the first 4,000 chars. `rank`: split the lowercased query on whitespace; tier 1 if every word is in `strong`, tier 2 if every word is in `strong + " " + weak`; skip docs whose `source` isn't in `sources`; sort by (group: 0 for `"fab"` else 1, tier, lowercased title, id).

- [ ] **Step 4: Run to verify they pass**

Run: `cd src-tauri && cargo test search::`
Expected: 8 passed.

- [ ] **Step 5: Commit** `feat(search): rank Fab and free-library assets for a query`.

---

### Task 2: Corpus, `search_all`, and categories on Fab items

**Files:**
- Modify: `src-tauri/src/search.rs` (corpus + command), `src-tauri/src/state.rs` (memo field), `src-tauri/src/library.rs` (`LibraryItem.categories`, `get_cached_library`), `src-tauri/src/lib.rs` (register commands)

**Interfaces:**
- Consumes: Task 1's `Doc`, `Hit`, `fab_docs`, `free_docs`, `rank`; `crate::sources::catalog::load(data_dir, lib)`; `library::load_cached_library`, `library::build_items`.
- Produces:
  - `pub fn corpus_key(data_dir: &Path) -> Vec<Option<std::time::SystemTime>>` (modified times of `library.json`, `catalogs/polyhaven.json`, `catalogs/ambientcg.json`, in that order).
  - `pub fn build_corpus(data_dir: &Path) -> Vec<Doc>` (missing or unreadable files contribute nothing).
  - `AppState.search_corpus: std::sync::Mutex<Option<(Vec<Option<SystemTime>>, std::sync::Arc<Vec<Doc>>)>>`, initialised `None`.
  - Command `search_all(state, query: String, sources: Vec<String>) -> Result<Vec<Hit>, String>`: reuse the memo when `corpus_key` is unchanged, else rebuild.
  - `LibraryItem.categories: Vec<String>` (category names, serialized `categories`).
  - Command `get_cached_library(state) -> Option<Vec<LibraryItem>>`: the cached library with local state, never touching the Epic session.

- [ ] **Step 1: Write the failing tests.**
  - `search::tests::build_corpus_reads_both_caches`: a temp data dir with a `library.json` (one asset, title "Castle Kit") and `catalogs/polyhaven.json` (one item, title "Medieval Wall"), written via the existing serializers; `build_corpus` returns 2 docs with sources `"fab"` and `"polyhaven"`.
  - `search::tests::corpus_rebuilds_when_a_cache_changes`: `corpus_key` before and after rewriting `catalogs/polyhaven.json` with a later modified time (set it with `File::set_modified`) differ.
  - `library::tests::maps_categories`: extend the existing `lib()` fixture with a category named "Medieval"; `to_library_items` yields `categories == ["Medieval"]`.

- [ ] **Step 2: Run to verify they fail**

Run: `cd src-tauri && cargo test search:: library::`
Expected: compile errors for `build_corpus`, `corpus_key`, `categories`.

- [ ] **Step 3: Implement** the functions and both commands as specified in Interfaces; register `search::search_all` and `library::get_cached_library` in `generate_handler!`.

- [ ] **Step 4: Run the whole suite**

Run: `cd src-tauri && cargo test 2>&1 | tail -5 && cargo clippy --all-targets -- -D warnings 2>&1 | tail -3`
Expected: all tests pass (112 before this plan + 11 new); clippy clean.

- [ ] **Step 5: Commit** `feat(search): search_all over the cached library and catalogs`.

---

### Task 3: The All tab

**Files:**
- Create: `src/all.ts`
- Modify: `src/api.ts`, `src/main.ts`, `src/free.ts`, `src/styles.css`

**Interfaces:**
- Consumes: Task 2's commands `search_all` → `Hit[]`, `get_cached_library` → `LibraryItem[] | null`, `LibraryItem.categories`.
- Produces:
  - `api.ts`: `type Hit = { source: "fab" | LibraryKey; id: string; tier: number }`; `searchAll(query: string, sources: string[]): Promise<Hit[]>`; `getCachedLibrary(): Promise<LibraryItem[] | null>`; `LibraryItem.categories: string[]`.
  - `free.ts`: `export async function ensureFreeLoaded(lib: LibraryKey): Promise<void>` (loads the catalog and states as the tab does, stale-then-refresh, without drawing the tab); `export function freeItem(lib: LibraryKey, id: string): CatalogItem | undefined`; `export function freeLoadError(lib: LibraryKey): string | null`; `export function freeRow(lib: LibraryKey, item: CatalogItem): HTMLTableRowElement` (the existing `row`, with the muted line prefixed by the library name, e.g. "Poly Haven · material · stone, brick").
  - `main.ts`: `row(item, opts?: { inAll?: boolean })`: with `inAll`, no checkbox cell, the muted categories line under the title, and when `state.user` is null the actions cell is `Sign in to download`. Also export through the context below.
  - `all.ts`: `renderAllTab(host: HTMLElement, ctx: AllCtx): void`, `hideAllTab(): void`, `redrawAllTab(): void`, where `interface AllCtx { fabItems(): LibraryItem[] | null; setFabItems(items: LibraryItem[]): void; fabRow(item: LibraryItem): HTMLTableRowElement; toast(m: string): void }`.

- [ ] **Step 1: Shell changes in `main.ts`.** `Tab = "all" | "fab" | LibraryKey`; `TABS` gets `{ id: "all", label: "All" }` first; `showTab("all")` calls `hideFreeTab()` then `renderAllTab(view, ctx)`; switching to any other tab calls `hideAllTab()`. Progress events and `refreshLocalState` call `redrawAllTab()` (a no-op when hidden). Boot honours `last === "all"`.

- [ ] **Step 2: `all.ts` state and load.** Module state kept across tab switches: `query`, `sources` (Set, all three on), `have` ("all" | "downloaded" | "missing"), `limit` (200), `hits`. On render: if `ctx.fabItems()` is null, `getCachedLibrary()` and `ctx.setFabItems` the result (null → remember "no cached library"); `ensureFreeLoaded` both libraries in parallel, redrawing as each finishes.

- [ ] **Step 3: Search and draw.** Input debounced 150 ms calls `searchAll(query, [...sources])`. Map each hit to its item (`fabItems()` by `assetId`; `freeItem(lib, id)`); **skip hits with no item**. Apply the Downloaded / Missing filter (Fab: `downloaded.length`; free: the item's completed sizes). Draw the toolbar (placeholder "Search everything…", chips Fab / Poly Haven / ambientCG, the filter, "N results"), then under "YOUR FAB LIBRARY (n)" a table of `ctx.fabRow(item)` rows, then under "FREE LIBRARIES (n)" a table of `freeRow` rows; page each table 200 rows with a "Show more" button as the existing tables do. Special lines: empty query → "Search N assets from Fab, Poly Haven and ambientCG" (N = loaded Fab items + both catalogs); no cached library and Fab chip on → "Sign in on the Fab tab to include your library"; a free library whose `freeLoadError` is set → "Couldn't load Poly Haven" / "Couldn't load ambientCG". Groups with 0 hits are hidden.

- [ ] **Step 4: Styles.** Group heading (small caps, muted, count), chip toggles reuse the existing chip styles; no new colours.

- [ ] **Step 5: Build**

Run: `node scripts/check-encoding.mjs && node node_modules/typescript/bin/tsc && node node_modules/vite/bin/vite.js build`
Expected: encoding check OK, no type errors, build succeeds.

- [ ] **Step 6: Commit** `feat(ui): All tab with combined search`.

---

### Task 4: End-to-end check and docs

**Files:**
- Modify: `README.md` (features list: one line for the All tab; usage: one step)

- [ ] **Step 1: Run the dev app** (`npm run tauri dev` from PowerShell with `$env:Path.Replace('"','')` and `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`; drive it with the scratch `e2e/cdp.mjs`). If memory is low, stop and tell the user rather than retrying.

- [ ] **Step 2: Check, recording each result:**
  - "medieval" shows the Fab group first, then mixed Poly Haven and ambientCG rows; a description-only Fab match sits below title/category matches.
  - "sci-fi" finds Fab assets in the Sci-Fi category.
  - Unticking Fab hides the Fab group; Missing hides downloaded rows.
  - A free Download from the All tab queues it (and asks for a folder when none is set); a Fab Download and Add to project work.
  - Switching to Fab and back keeps the query; restarting opens on All.
  - Signed out: never log out the user's real Epic session. Instead, from the debugging port, temporarily set the frontend's signed-in user to null and redraw the All tab; Fab rows must show "Sign in to download". Then reload the app.

- [ ] **Step 3: README** lines, encoding check, commit `docs: All tab`.

- [ ] **Step 4: Restore** test-only config (`last_tab`, any scratch library folder) and stop the dev app.
