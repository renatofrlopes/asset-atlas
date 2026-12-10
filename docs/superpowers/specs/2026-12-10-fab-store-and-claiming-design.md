# Fab store in search, and claiming free Fab listings: design

## Intent

This is stage 2 of combined search; stage 1 is `2026-12-09-combined-search-design.md`. The All tab
already searches the user's own Fab library, Poly Haven and ambientCG. Stage 2:

- adds the **Fab store** to that search;
- lets the user **claim free Fab listings into their library**, in bulk:
  - every free listing in the current search;
  - **Fab's limited-time free picks**, a few normally paid listings that Fab gives away for about two
    weeks. Claimed in time, they are kept for good.

Once claimed, a listing is part of the user's Fab library. It downloads and goes into projects like
anything else they own.

Fab has no public API for this. The app uses fab.com's own website endpoints from inside a fab.com page,
the way the user's browser does. The owner wants this said plainly in the app the first time it's used.

## Goals

- **Unreal listings only (owner's choice).** The app reads the Fab library through the launcher's
  endpoint, which lists only assets with an Unreal Engine format. So the store groups, "Claim all" and
  the free picks include only listings with an Unreal Engine format, and everything claimed shows up in
  the app. Free picks without an Unreal format are listed greyed out as "not for Unreal" and are never
  claimed.

- **Store results in the All tab:** search also returns Fab store listings, in two new groups after
  "Free libraries":
  - **"Free on Fab":** free listings, each with a **Claim** button;
  - **"Fab store":** paid listings, shown with their price and an **Open on fab.com** link.
- **Owned listings say so:** a store listing the user already owns shows "In your library" in place of
  Claim.
- **Claim all free results:** the "Free on Fab" group header gets **Claim all (N)**. It claims every
  free listing that matches the current query and isn't owned yet, including results beyond the
  first page.
- **Free picks:**
  - The Fab tab's toolbar gets a **Free this period** button. It opens a dialog listing the current
    limited-time free listings, each with its state (claimed or not), and **Claim all**.
  - When a new set of picks has unclaimed listings, the button shows a badge (a dot and the count). It
    is checked at app start and at most every 6 hours while the app runs. There are no OS notifications.
  - **The check at start (my call):**
    - It runs only if the notice was accepted.
    - It loads the hidden fab.com page for the check and closes it afterwards, unless a store feature is
      in use, to free memory.
    - If fab.com is signed out or shows a challenge, it stays quiet: no window pops up and no error is
      shown. The badge is then based on picks the user hasn't seen yet in the dialog, since claimed
      state isn't known.
- **Claims run as one job in the download panel,** for example "Claiming free listings: 7 / 23", with
  Cancel.
  - Claims are paced at one every 2 seconds.
  - The job stops at the first sign of throttling or a Cloudflare challenge, with a clear message.
  - Afterwards the app refreshes the Fab library, so newly claimed listings appear there with Download
    and Add to project.
- **First-use notice:** the first time the user turns on the Fab store source or opens Free this
  period, a dialog explains the access (exact copy below) and asks to continue. The choice is
  remembered. Declining leaves the store features off; the user can turn them on later the same way.

## Non-goals

- Buying paid listings, carts, or anything involving payment. Paid listings only link to fab.com.
- Listings without an Unreal Engine format (owner's choice; see Goals).
- Bulk claiming whole collections or sellers (e.g. all free Quixel Megascans). The owner may want this
  later, on the same pacing.
- Using the launcher sign-in for fab.com. Earlier work showed fab.com doesn't accept that token.
- Reviews, ratings, or full listing pages inside the app.

## Anti-goals

- **No hammering fab.com:**
  - claims are sequential and paced;
  - search requests are only sent when the user searches (debounced, as today);
  - the free-picks check runs at most every 6 hours.
- **No silent failures:** a claim that didn't happen must never be shown as claimed. Each listing's end
  state comes from fab.com's answer, not from the app's guess.
- **The fab.com page gets no power over the app:**
  - the page can only hand back the results of requests the app asked for;
  - it can't call any other app command or read app data;
  - it can't start downloads, write files, or reach the launcher session.
- **No fab.com credentials handled by the app:**
  - the user signs in on fab.com's own page;
  - the app never sees or stores the password;
  - cookies stay in that page's browser storage.

## Approach

**How the app reaches fab.com.** The owner chose **A**, "first", leaving room to revisit.

- **A. Everything runs inside a fab.com page (chosen).**
  - The app keeps a hidden fab.com window and makes its requests from there with the page's own
    `fetch`: store search, ownership, free picks and claims.
  - Requests carry the user's fab.com cookies and Cloudflare clearance, exactly as in their browser,
    which is how community claim scripts work.
  - One path, and the most robust against Cloudflare.
  - Costs a hidden web page (about 100 MB while in use) and a slower first search while it loads.
- **B. The window only signs in; the app makes direct requests with copied cookies.** Faster and lighter,
  but Cloudflare ties clearance to the browser, so direct requests risk being blocked at any time.
- **C. Direct public search, window only for claims.** Store results would work without a fab.com
  sign-in, but search inherits B's risk and there are two paths to maintain.

**Claiming scope.** The owner chose **bulk** claiming, from two sources:
- (1) every free result of the current search;
- (2) Fab's limited-time free picks.

Whole collections or sellers (3) were set aside as the heaviest on fab.com.

## Design

### The fab.com page

- A Tauri webview window on `https://www.fab.com/`. It is created the first time a store feature is
  used, and the app reuses it for its lifetime.
- **Hidden** normally. It is shown when the user must act there:
  - signing in;
  - a Cloudflare "confirm you're human" check.

  In both cases the window title says what to do, e.g. "Sign in to fab.com, then close this window".
- **Signed-in detection:** after each load, the app asks the page for fab.com's user context (an
  endpoint the site itself uses, e.g. `/i/users/context`). Signed-in state shows in the app as
  "fab.com: signed in as …" / "Sign in to fab.com". The display name is shown only in the UI and never
  logged.
- **Requests:**
  - The app sends the page a small script: a `fetch` to a fixed list of fab.com endpoint paths, with
    the CSRF header fab.com expects (read from its `fab_csrftoken` cookie) on POSTs.
  - The page returns `{status, body}` for each request. The app treats every body as untrusted data
    and parses it in Rust.
- **The bridge back to the app** must be narrow (see Anti-goals). One acceptable shape:
  - the page navigates to a special URL carrying a request id and result;
  - the app's navigation handler intercepts and cancels it, as the Epic login window already does.

  How exactly is left to the builder. The fab.com origin must not be granted the app's IPC
  capabilities.
- **Detecting trouble:**
  - an HTTP 403/429 is throttling;
  - an HTML response where JSON was expected is a Cloudflare challenge or sign-in page;
  - a 401 means signed out.

  Each maps to a clear state: "fab.com asked to confirm you're human: [Show fab.com]", "Signed out of
  fab.com: [Sign in]", "fab.com is limiting requests; try again later".

- **Same account as the launcher (my call).** fab.com is signed in separately, so it could be a
  different Epic account. The app compares the fab.com account with the launcher account. Ids are
  compared in memory and never logged. If the builder finds no account id in fab.com's responses, the
  display names are compared instead.
  - On a mismatch, claiming is refused: "fab.com is signed in to a different Epic account than the app.
    Sign in to fab.com with the same account to claim."
  - Store search still works.
  - Claims are never made while the launcher session is signed out, because the app couldn't check the
    account.

### First-use notice (exact copy)

Title: **Use fab.com from the app?**

> Fab store search and claiming free listings work by using fab.com's website from inside the app, the
> same way your browser does. This isn't an official Epic API: it can stop working whenever Fab changes
> its site, and Fab may limit or block heavy use. You'll sign in to fab.com in its own window; the app
> never sees your password.

Buttons: **Use fab.com** (primary) / **Not now**.

The answer is stored in config as `fabStore: "accepted" | "declined" | null`.

### All tab

- A fourth source toggle, **Fab store**. It is off until the notice is accepted; turning it on shows
  the notice if needed.
- Store search runs when the query changes and the toggle is on, debounced as the local search is.
  - Two store requests per query: free listings and paid listings, each the first page (about 24
    results).
  - Results render as they arrive. The local groups never wait for the store.
- Group order: "Your Fab library", "Free libraries", "Free on Fab", "Fab store".
- **A store row** shows:
  - the thumbnail, title and seller;
  - "Free" or the price as fab.com gives it (currency per the user's fab.com region);
  - the listing type (e.g. 3D Model, Material);
  - for free listings, **Claim**, or "In your library" when owned;
  - for paid listings, **Open on fab.com**.
- A listing the user owns that is also in "Your Fab library" is not repeated in the store groups.
- **Ownership** is looked up in one bulk request per page of results, using the listing-states endpoint
  the site uses. It needs a fab.com sign-in; signed out, the rows show "Sign in to fab.com to claim"
  in place of Claim.
- **Claim all (N)** in the "Free on Fab" header:
  - N is fab.com's total count of free matches for the query, minus owned ones on the pages already
    seen.
  - Clicking it asks first: "Claim up to N free listings matching 'medieval'? This takes about M
    minutes." It then pages through all free results and claims the unowned ones.
  - Hard cap of 500 per run; the confirmation says so if N is larger.
- Store errors show in place of those groups, like the free-library errors (e.g. "Fab store: signed out
  of fab.com [Sign in]"). They never hide the local groups.

### Free this period

- Button in the Fab tab toolbar. A dot and count are shown when unclaimed picks exist.
- The dialog lists the current picks: thumbnail, title, seller, normal price, the date the free period
  ends (if fab.com gives one), and "Claimed" or "Not claimed".
  - Buttons: **Claim all** (unclaimed only) and **Close**.
  - Each row also has its own **Claim**.
- How the app finds the picks is for the builder to establish from fab.com (see Left to the builder).
  It must be the same set fab.com's home page shows as limited-time free.

### Claim job

- One queue job per Claim / Claim all click. Single-row claims are also jobs, so everything shows in
  the panel.
- For each listing, in order:
  1. Skip if owned.
  2. Send the add-to-library request.
  3. Record the outcome as claimed, already owned, needs checkout, or failed with the reason.

  **Licenses (my call):** when a listing has a free license, that one is claimed, even if other
  licenses are paid (e.g. Personal free, Professional paid). This is what fab.com's own "Add to My
  Library" button does. Only listings with no free license are reported as "needs checkout on fab.com",
  with a link.
- **Pacing:** 2 seconds between claims, then:
  - on 429 or 403: stop, and report "fab.com is limiting requests, try again later";
  - on a Cloudflare challenge: stop, and show the fab.com window.
- **Result line** in the panel, e.g. "Claimed 21, already owned 1, needs checkout 1". The details (which
  listing, which outcome) appear in a small report dialog opened from the job row.
- **Cancel** stops after the claim in flight.
- **When the job ends,** the app refreshes the Fab library (the existing library refresh) if anything
  was claimed. It also refreshes the free-picks badge.

### Config and storage

- `fabStore` (notice answer) in config.
- Free-picks check: the last check time and the set of pick ids seen, kept in `data_dir`, so the badge
  appears only for new, unclaimed picks.
- Nothing about the fab.com session is stored by the app; the webview keeps its own cookies.

## Constraints

- No new network destinations other than `www.fab.com` (and its image CDN for thumbnails).
- The privacy rules for the public repo apply to logs and tests: no account names, ids or cookies in
  test fixtures. Recorded sample responses must be scrubbed.
- Works on Windows, macOS and Linux (Tauri webviews: WebView2, WKWebView, WebKitGTK).

## Testing

- **Rust unit tests on recorded, scrubbed fab.com responses:**
  - search parsing (free vs paid, price, thumbnail, listing type);
  - listing-states parsing;
  - free-picks parsing;
  - add-to-library outcome mapping (204/200 claimed; 409 or similar already owned; checkout required;
    429/403 throttled; HTML challenge; 401 signed out);
  - "Claim all" paging and the 500 cap;
  - de-duplication against the user's library.
- **Claim job:** the pacing and stop rules, using a fake requester (no network).
- **Bridge:** the fab.com page can only return results for request ids the app issued. A result for an
  unknown id is ignored.
- **End to end with the owner's own fab.com account, only after asking the owner each time:**
  - the notice;
  - sign-in;
  - a store search;
  - claiming one free listing;
  - Claim all on a small query (≤ 3 listings);
  - the free-picks dialog;
  - the library refresh showing the claimed items.

## Left to the builder

- **The exact fab.com endpoints and their parameters,** verified against the live site from inside the
  fab.com page: search with `is_free`, listing states, prices, add-to-library, the user context, and the
  source of the limited-time free picks. `egs-api` 0.14 (`src/api/fab.rs`) lists most of these paths as
  a starting point. The builder confirms each before relying on it, and records sample responses
  (scrubbed) as test fixtures.
- **The bridge mechanism** between the fab.com page and the app, within the anti-goals.
- **Whether the hidden window closes after inactivity** to free memory.
- **How the paid group's price is formatted.**
