# Combined search: design (stage 1)

## Intent

Asset Atlas now has three sources in three tabs: the user's Fab library, Poly Haven and ambientCG. To
find assets for a theme or art direction ("medieval", "stylized village", "rusty metal"), the user
today searches each tab separately. This project adds one search across all of them, so a single query
shows everything the user already owns or can get for free.

This is **stage 1**: the user's own Fab library plus the free libraries. **Stage 2** (later, separate
design) adds the Fab store (free listings with a Claim button, then paid listings). It depends on
fab.com's undocumented website API, which Epic hasn't sanctioned, and the owner chose to do stage 1
first. Stage 1 must leave room for it: the result list gets more groups added after the existing ones.

## Goals

- A new **All** tab with one search box that searches the Fab library, Poly Haven and ambientCG at once.
- Theme search works for Fab assets too: they match on **title, categories and description**, not only
  title. (Epic's library reply already has `categories` and an HTML `description` for every asset; the
  app stores them in `library.json` but drops them today.)
- Results in one ranked list: **the user's Fab library first, then the free libraries.**
- Every result row has the same actions as in its own tab, so the user can download or add to a
  project without leaving the All tab.

## Non-goals

- The Fab store and claiming free listings (stage 2).
- Smart or fuzzy matching: synonyms, typo tolerance, AI or "similar look" search. A word like
  "stylized" matches only where it appears in the asset's text.
- Kind (Material / HDRI / Model) and license filters in the All tab. Fab assets have no kind, and both
  free libraries are CC0 today. The single-library tabs keep their filters.
- Changing the Fab, Poly Haven or ambientCG tabs, apart from what sharing code requires.

## Anti-goals

- Typing must stay instant with every source loaded (about 2,600 assets today).
- Opening the All tab must not block on the network: cached catalogs show at once, as in the free tabs.
- Description matches must not drown out real ones. A description that only mentions "medieval" in
  passing ranks below an asset with "Medieval" in its title or categories.

## Approaches

The owner chose **A**.

- **A. A new All tab with one merged list (chosen).** All matches in one ranked view, and stage 2's store
  results join the same list. Costs a table that can show both Fab rows and free-library rows.
- **B. A search box above the tabs that filters every tab at once, with match counts per tab.** Least
  work, but the user clicks through tabs to see matches, so it isn't really one search.
- **C. An "include other sources" checkbox in each tab's search.** Dropped: the Fab tab would start
  showing Poly Haven rows.

## Design

### Tab and layout

- Tab bar becomes **All · Fab · Poly Haven · ambientCG**. The app still opens on the last used tab
  (`last_tab` gains the value `"all"`).
- Toolbar: search box ("Search everything…"), one toggle chip per source (Fab, Poly Haven, ambientCG,
  all on by default), the Downloaded / Missing filter, and a result count ("48 results").
- List, grouped, with a small heading per group and its count:

```
YOUR FAB LIBRARY (12)
[img] Medieval Village Kit      Fab · Medieval, Buildings    [5.8 ▾] [Download] [Add to project]
[img] Castle Interior           Fab · Medieval, Interior     [5.7 ▾] [Download] [Add to project]
FREE LIBRARIES (36)
[img] Medieval Wall             Poly Haven · material · stone, brick, wall      CC0  [Download]
[img] Bricks 076                ambientCG · material · brick, old               CC0  [Download]
```

- Each row: thumbnail, title, a source label plus categories (Fab) or kind and tags (free), and the
  same actions and ✔ / incomplete / progress states as the row in its own tab. Free rows download at
  the shared free size and into the shared library folder, as in the free tabs. Clicking a free title
  opens its page, as in the free tabs.
- **Per-row actions only (my call):** no checkboxes or "Download selected" / "Add selected to project"
  bulk buttons in the All tab. Bulk work stays in the Fab tab. Mixing Fab and free rows in one
  selection would double the row and toolbar work.
- **Downloaded / Missing:** "downloaded" means any engine version (Fab) or any size (free) is complete,
  as in each tab. The free tabs' default commercial-license filter doesn't apply here.
- **Empty search box:** show a short hint with the total searchable count ("Search 2,633 assets from
  Fab, Poly Haven and ambientCG"), not the full list.
- The search text, chips and filter are kept while switching tabs during a session.

### Matching and ranking

- Case-insensitive. The query is split into words; **every word must match** somewhere in the asset's
  text (the same rule as the free tabs).
- Searchable text per asset:
  - Fab: title, category names, and the description with HTML tags and entities removed.
  - Free: title, id, categories and tags (as the free tabs already do).
- **Tier 1:** every word is found in the strong fields (title, id, categories, tags).
  **Tier 2:** at least one word is found only in the description (Fab only).
- Order: group (Fab library, then free libraries), then tier, then title A to Z. Within the free group,
  Poly Haven and ambientCG are interleaved by tier and title, not listed one library after the other.
- Matching and ranking live in Rust, in one pure function with unit tests (the project has no
  frontend test runner; the Rust suite is where behavior is pinned). The UI asks it for ordered hits,
  debounced while typing, and draws them.

### Data

- Fab: `LibraryItem` gains `categories: Vec<String>` and a plain-text description used for search.
  The Fab group searches the cached `library.json` whether or not the user is signed in (the owner
  chose this). While signed out, which includes after sign-out, an expired session and the startup
  sign-in check, Fab rows still appear but show "Sign in to download" in place of their buttons. Only
  if there is no cached library at all does the Fab group show one line, "Sign in on the Fab tab to
  include your library". The free groups work either way.
- Free: the cached catalogs (`data_dir/catalogs/<key>.json`). A catalog that has never been fetched is
  fetched when the All tab opens; a stale one is served at once and refreshed in the background, as in
  the free tabs. A library that can't be loaded shows "Couldn't load Poly Haven" in its place, without
  blocking the others.

### Stage 2 hook

- Groups are an ordered list, so stage 2 appends "Free on Fab" and "Fab store" groups after "Free
  libraries" without reworking the list.

## Testing

- Rust unit tests for the search function: every-word rule; tier 1 above tier 2; Fab group before free;
  interleaving of the two free libraries; HTML stripped from descriptions (a word inside a tag or URL
  doesn't match); empty query returns nothing; source toggles exclude a source.
- Rust test that `to_library_items` carries categories and the stripped description.
- End-to-end check in the running app (dev build, as for the free tabs): search, download from the All
  tab, Add to project, switching tabs keeps the query, signed-out Fab group.

## Left to the builder

- How the search function gets its data (passed from the frontend, or read from the caches in Rust),
  and the module layout.
- Whether All tab rows reuse the existing Fab and free row code or share a new row component.
- The debounce delay and paging (the existing tables page 200 rows at a time).
- How long a stripped description is kept for search.
