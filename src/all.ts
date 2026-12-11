// The All tab: one search across the Fab library and the free libraries. Matching and ranking happen in
// Rust (search_all); this draws the hits with each source's own row.
import { api, type Hit, type LibraryItem, type LibraryKey, type StoreListing } from "./api";
import { confirmClaimAll, ensureAccepted, storeRow } from "./fabstore";
import {
  ensureFreeLoaded,
  freeCount,
  freeDone,
  freeItem,
  freeLoadError,
  freeRow,
  setFreeObserver,
} from "./free";

export interface AllCtx {
  /** The Fab items the app holds, or null if none were loaded yet. */
  fabItems(): LibraryItem[] | null;
  setFabItems(items: LibraryItem[]): void;
  fabRow(item: LibraryItem): HTMLTableRowElement;
  /** Called before the Fab rows are drawn again, so the old rows can be let go. */
  clearFabRows(): void;
  signedIn(): boolean;
  toast(m: string): void;
  /** A claim run with this queue key is queued or running. */
  jobActive(key: string): boolean;
}

type Source = "fab" | LibraryKey;
type Have = "all" | "downloaded" | "missing";
const PAGE = 200;
const FREE: LibraryKey[] = ["polyhaven", "ambientcg"];
const SOURCE_LABEL: Record<Source, string> = { fab: "Fab", polyhaven: "Poly Haven", ambientcg: "ambientCG" };

// Kept across tab switches for the session.
const st = {
  query: "",
  sources: new Set<Source>(["fab", "polyhaven", "ambientcg"]),
  have: "all" as Have,
  fabLimit: PAGE,
  freeLimit: PAGE,
  hits: [] as Hit[],
  /** The last search failed: shown in place of "Nothing matches." */
  error: null as string | null,
  /** No cached Fab library on disk (never signed in on this computer, or the cache was removed). */
  noFabCache: false,
  /** Fab store results on (off until the user accepts the fab.com notice). */
  store: false,
  /** "free": leave out paid store listings (and don't ask fab.com for them). */
  price: "any" as "any" | "free",
};

/** One store group (free or paid): the pages loaded so far for `query`. */
interface StoreGroup {
  query: string;
  listings: StoreListing[];
  next: string | null;
  loading: boolean;
  error: string | null;
  /** Listings the fab.com account owns (free group). */
  owned: Set<string>;
  /** fab.com answered signed in (free group). */
  signedIn: boolean;
  /** Ask again, but keep showing these rows until the answer comes. */
  stale: boolean;
}
const emptyGroup = (): StoreGroup => ({
  query: "",
  listings: [],
  next: null,
  loading: false,
  error: null,
  owned: new Set(),
  signedIn: false,
  stale: false,
});
const storeGroups: Record<"free" | "paid", StoreGroup> = { free: emptyGroup(), paid: emptyGroup() };

/** Something changed on fab.com (a claim finished, a sign-in): ask again for the shown query. */
/** A listing was just claimed: show it as owned at once. */
export function markOwned(uid: string): void {
  storeGroups.free.owned.add(uid);
}

export function storeChanged(): void {
  storeGroups.free.stale = true;
  storeGroups.paid.stale = true;
  if (ctx && st.store) void loadStore(false);
  else if (ctx) drawResults();
}
let storeSeq = 0;
let storeTimer: number | undefined;
let ctx: AllCtx | null = null;
let tableHost: HTMLElement | null = null;
let countLabel: HTMLElement | null = null;
let searchSeq = 0;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<HTMLElementTagNameMap[K]> & { className?: string } = {},
  ...children: (Node | string | null | false)[]
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  Object.assign(e, props);
  for (const c of children) if (c !== null && c !== false) e.append(c);
  return e;
}

export function renderAllTab(host: HTMLElement, c: AllCtx): void {
  ctx = c;
  setFreeObserver({ redraw: redrawAllTab, toast: c.toast });
  draw(host);
  if (c.fabItems() === null) {
    void api
      .getCachedLibrary()
      .then((items) => {
        st.noFabCache = items === null;
        if (items) c.setFabItems(items);
      })
      .catch(() => (st.noFabCache = true))
      .finally(redrawAllTab);
  }
  for (const lib of FREE) ensureFreeLoaded(lib);
  void runSearch();
}

/** Another tab took the view. */
export function hideAllTab(): void {
  ctx = null;
  tableHost = null;
  countLabel = null;
  setFreeObserver(null);
}

/** Something the results show changed (a download, a catalog load): search again and redraw. */
export function redrawAllTab(): void {
  if (ctx) void runSearch();
}

async function runSearch() {
  const seq = ++searchSeq;
  let hits: Hit[] = [];
  let error: string | null = null;
  if (st.query.trim()) {
    try {
      hits = await api.searchAll(st.query, [...st.sources]);
    } catch (e) {
      error = String(e);
    }
  }
  if (seq !== searchSeq) return; // a newer search is on its way
  st.hits = hits;
  st.error = error;
  drawResults();
  // fab.com is asked only once typing settles, and not again for a query it already answered.
  clearTimeout(storeTimer);
  if (st.store) storeTimer = window.setTimeout(() => void loadStore(false), 600);
}

/** Fetches the first store page of both groups for the current query (or the next page when `more`). */
async function loadStore(more: boolean, only?: "free" | "paid") {
  const q = st.query.trim();
  if (!st.store || !q) return;
  const seq = more ? storeSeq : ++storeSeq;
  for (const kind of only ? [only] : (["free", "paid"] as const)) {
    if (kind === "paid" && st.price === "free") continue;
    const g = storeGroups[kind];
    const refresh = !more && g.query === q && g.stale;
    if (!more && g.query === q && !g.error && !g.stale) continue; // already have this query
    if (more && (!g.next || g.loading)) continue;
    if (!more && !refresh) Object.assign(g, { ...emptyGroup(), query: q });
    g.stale = false;
    // A refresh asks for the first page again quietly: the rows stay until it answers.
    if (!refresh) {
      g.loading = true;
      drawResults();
    }
    try {
      const page = await api.storeSearch(q, kind === "free", more ? g.next : null);
      if (seq !== storeSeq || g.query !== q) return; // the query changed meanwhile
      // A refresh only learns what is owned now: rows stay where they are, so nothing jumps.
      if (!refresh) {
        g.listings.push(...page.listings.filter((l) => !g.listings.some((x) => x.uid === l.uid)));
        g.next = page.next;
      }
      for (const u of page.owned) g.owned.add(u);
      if (kind === "free") g.signedIn = page.signedIn;
    } catch (e) {
      if (seq !== storeSeq) return;
      g.error = String(e);
    } finally {
      if (g.query === q) g.loading = false;
    }
    drawResults();
  }
}

function draw(host: HTMLElement) {
  const search = el("input", {
    type: "search",
    placeholder: "Search everything…",
    value: st.query,
    className: "search",
  });
  let t: number | undefined;
  search.oninput = () => {
    clearTimeout(t);
    t = window.setTimeout(() => {
      st.query = search.value;
      st.fabLimit = PAGE;
      st.freeLimit = PAGE;
      void runSearch();
    }, 150);
  };
  const chips = (["fab", "polyhaven", "ambientcg"] as Source[]).map((src) => {
    const on = st.sources.has(src);
    return el("button", {
      className: `chip ${on ? "on" : ""}`,
      textContent: SOURCE_LABEL[src],
      title: on ? `Leave out ${SOURCE_LABEL[src]}` : `Include ${SOURCE_LABEL[src]}`,
      onclick: () => {
        if (on) st.sources.delete(src);
        else st.sources.add(src);
        draw(host);
        void runSearch();
      },
    });
  });
  const storeChip = el("button", {
    className: `chip ${st.store ? "on" : ""}`,
    textContent: "Fab store",
    title: st.store ? "Leave out the Fab store" : "Include Fab store listings (Unreal Engine)",
    onclick: async () => {
      if (!st.store && !(await ensureAccepted())) return;
      st.store = !st.store;
      draw(host);
      if (st.store) void loadStore(false);
    },
  });
  const haveSel = el("select", {});
  for (const [v, label] of [
    ["all", "All"],
    ["downloaded", "Downloaded"],
    ["missing", "Missing"],
  ] as [Have, string][])
    haveSel.append(el("option", { value: v, textContent: label, selected: st.have === v }));
  haveSel.onchange = () => {
    st.have = haveSel.value as Have;
    drawResults();
  };
  const priceSel = el("select", { title: "Price" });
  for (const [v, label] of [
    ["any", "Any price"],
    ["free", "Free only"],
  ] as ["any" | "free", string][])
    priceSel.append(el("option", { value: v, textContent: label, selected: st.price === v }));
  priceSel.onchange = () => {
    st.price = priceSel.value as "any" | "free";
    drawResults();
    if (st.store) void loadStore(false);
  };
  countLabel = el("span", { className: "count" });
  tableHost = el("div", { className: "table-host" });
  host.replaceChildren(el("div", { className: "toolbar wrap" }, search, ...chips, storeChip, haveSel, priceSel, countLabel), tableHost);
  drawResults();
  search.focus();
}

/** Under the free store group: "Claim all" when signed in to fab.com, else how to sign in. */
function claimBar(g: StoreGroup): HTMLElement {
  if (!g.signedIn)
    return el(
      "p",
      { className: "muted group-note" },
      "Sign in to fab.com to claim these. ",
      el("button", { textContent: "Sign in to fab.com", onclick: () => void api.fabShow() }),
      " ",
      el("button", { textContent: "I've signed in", onclick: () => storeChanged() }),
    );
  const q = g.query;
  const running = ctx?.jobActive(`claim:query:${q.toLowerCase()}`) ?? false;
  return el(
    "p",
    { className: "group-note" },
    el("button", {
      textContent: running ? "Claiming all…" : "Claim all free results",
      disabled: running,
      title: "Add every free result of this search you don't own to your Fab library",
      onclick: async () => {
        if (!(await confirmClaimAll(q))) return;
        try {
          if (!(await api.startClaim(null, q))) ctx?.toast("Already claiming these.");
        } catch (e) {
          ctx?.toast(`Could not claim: ${e}`);
        }
      },
    }),
  );
}

function fabHave(i: LibraryItem): boolean {
  return i.downloaded.length > 0;
}

function keep(done: boolean): boolean {
  return st.have === "all" || (st.have === "downloaded") === done;
}

function drawResults() {
  if (!ctx || !tableHost || !countLabel) return;
  ctx.clearFabRows();
  const fabItems = ctx.fabItems() ?? [];
  const byId = new Map(fabItems.map((i) => [i.assetId, i]));
  const fab: LibraryItem[] = [];
  const free: { lib: LibraryKey; id: string }[] = [];
  for (const h of st.hits) {
    // A source just turned off disappears at once, before the new search comes back.
    if (!st.sources.has(h.source)) continue;
    if (h.source === "fab") {
      const item = byId.get(h.id);
      // A hit the view has no item for yet (its list is still loading) is left out, not drawn broken.
      if (item && keep(fabHave(item))) fab.push(item);
    } else if (freeItem(h.source, h.id) && keep(freeDone(h.source, h.id))) {
      free.push({ lib: h.source, id: h.id });
    }
  }

  const notes: HTMLElement[] = [];
  if (st.sources.has("fab") && st.noFabCache && !ctx.signedIn())
    notes.push(el("p", { className: "muted group-note", textContent: "Sign in on the Fab tab to include your library" }));
  for (const lib of FREE)
    if (st.sources.has(lib) && freeLoadError(lib))
      notes.push(el("p", { className: "muted group-note", textContent: `Couldn't load ${SOURCE_LABEL[lib]}` }));

  if (!st.query.trim()) {
    const n = fabItems.length + FREE.reduce((sum, lib) => sum + freeCount(lib), 0);
    countLabel.textContent = "";
    tableHost.replaceChildren(
      ...notes,
      el("p", {
        className: "empty",
        textContent: `Search ${n.toLocaleString()} assets from Fab, Poly Haven and ambientCG`,
      }),
    );
    return;
  }

  const total = fab.length + free.length;
  countLabel.textContent = `${total} result${total === 1 ? "" : "s"}`;
  const parts: Node[] = [...notes];
  if (fab.length) {
    parts.push(el("h3", { className: "group-head", textContent: `Your Fab library (${fab.length})` }));
    const head = el(
      "tr",
      {},
      el("th", { textContent: "✔", title: "Downloaded" }),
      el("th", {}),
      el("th", { textContent: "Title" }),
      el("th", { textContent: "Size", className: "num" }),
      el("th", { textContent: "UE" }),
      el("th", {}),
    );
    const body = el("tbody");
    for (const item of fab.slice(0, st.fabLimit)) body.append(ctx.fabRow(item));
    parts.push(el("table", {}, el("thead", {}, head), body));
    if (fab.length > st.fabLimit)
      parts.push(
        el("button", {
          className: "more",
          textContent: `Show more (${fab.length - st.fabLimit} remaining)`,
          onclick: () => {
            st.fabLimit += PAGE;
            drawResults();
          },
        }),
      );
  }
  if (free.length) {
    parts.push(el("h3", { className: "group-head", textContent: `Free libraries (${free.length})` }));
    const head = el(
      "tr",
      {},
      el("th", { textContent: "✔", title: "Downloaded" }),
      el("th", {}),
      el("th", { textContent: "Title" }),
      el("th", { textContent: "Type" }),
      el("th", { textContent: "License" }),
      el("th", {}),
    );
    const body = el("tbody");
    for (const f of free.slice(0, st.freeLimit)) body.append(freeRow(f.lib, freeItem(f.lib, f.id)!));
    parts.push(el("table", {}, el("thead", {}, head), body));
    if (free.length > st.freeLimit)
      parts.push(
        el("button", {
          className: "more",
          textContent: `Show more (${free.length - st.freeLimit} remaining)`,
          onclick: () => {
            st.freeLimit += PAGE;
            drawResults();
          },
        }),
      );
  }
  let storeShown = 0;
  if (st.store && st.have !== "downloaded")
    for (const kind of ["free", "paid"] as const) {
      const g = storeGroups[kind];
      if (g.query !== st.query.trim() || (kind === "paid" && st.price === "free")) continue;
      storeShown += g.listings.length;
      if (!g.listings.length && !g.loading && !g.error) continue;
      const n = `${g.listings.length}${g.next ? "+" : ""}`;
      parts.push(
        el("h3", {
          className: "group-head",
          textContent: `Fab store: ${kind === "free" ? "free" : "paid"} (${n})`,
        }),
      );
      if (g.listings.length) {
        const head = el(
          "tr",
          {},
          el("th", {}),
          el("th", {}),
          el("th", { textContent: "Title" }),
          el("th", { textContent: "Type" }),
          el("th", { textContent: "Price" }),
          el("th", {}),
        );
        const c = ctx;
        const rows = g.listings.map((l) =>
          storeRow(
            l,
            { owned: g.owned.has(l.uid), signedIn: g.signedIn, claiming: c.jobActive(`claim:${l.uid}`) },
            c.toast,
          ),
        );
        parts.push(el("table", {}, el("thead", {}, head), el("tbody", {}, ...rows)));
      }
      if (kind === "free" && g.listings.length && !g.loading) parts.push(claimBar(g));
      if (g.error) parts.push(el("p", { className: "muted group-note", textContent: `Fab store: ${g.error}` }));
      else if (g.loading) parts.push(el("p", { className: "muted group-note", textContent: "Searching the Fab store…" }));
      else if (g.next)
        parts.push(
          el("button", {
            className: "more",
            textContent: "Show more",
            onclick: () => void loadStore(true, kind),
          }),
        );
    }
  if (st.error) parts.push(el("p", { className: "empty", textContent: `Search failed: ${st.error}` }));
  else if (!total && !storeShown && !(st.store && (storeGroups.free.loading || (st.price === "any" && storeGroups.paid.loading))))
    parts.push(el("p", { className: "empty", textContent: "Nothing matches." }));
  // Emptying the host for a moment drops its scroll position; put it back.
  const top = tableHost.scrollTop;
  tableHost.replaceChildren(...parts);
  tableHost.scrollTop = top;
}
