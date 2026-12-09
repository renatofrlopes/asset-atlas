// Free-library tabs (Poly Haven, ambientCG): browse a library's catalog and download assets into the
// library folder, through the same queue as Fab downloads.
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type AssetKind, type AssetState, type CatalogItem, type LibraryKey } from "./api";

const PAGE = 200;
const SIZES = ["1K", "2K", "4K", "8K"];
const KIND_LABEL: Record<AssetKind, string> = {
  material: "Materials",
  hdri: "HDRIs",
  model: "Models",
  decal: "Decals",
  other: "Other",
};
const KIND_ONE: Record<AssetKind, string> = {
  material: "Material",
  hdri: "HDRI",
  model: "Model",
  decal: "Decal",
  other: "Other",
};
type Have = "all" | "downloaded" | "missing";
type LicenseFilter = "commercial" | "commercialAll" | "all";

interface LibState {
  items: CatalogItem[];
  /** Lowercased title, id, tags and categories, for search. */
  hay: Map<string, string>;
  /** Items by id, for the All tab. */
  byId: Map<string, CatalogItem>;
  fetchedAt: number;
  note: string | null;
  error: string | null;
  loading: boolean;
  loaded: boolean;
  states: Record<string, AssetState>;
  search: string;
  kind: AssetKind | "all";
  have: Have;
  license: LicenseFilter;
  limit: number;
  /** Downloads being planned (the button shows a wait until the queue takes them). */
  starting: Set<string>;
}

const libs = new Map<LibraryKey, LibState>();
const shared = { folder: undefined as string | null | undefined, size: "2K" };
let current: { lib: LibraryKey; host: HTMLElement; toast: (m: string) => void } | null = null;
let tableHost: HTMLElement | null = null;
let countLabel: HTMLElement | null = null;
/** The All tab, when it's on screen: told when a library's items or states change. */
let outside: { redraw: () => void; toast: (m: string) => void } | null = null;

const LIB_NAME: Record<LibraryKey, string> = { polyhaven: "Poly Haven", ambientcg: "ambientCG" };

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

function libState(lib: LibraryKey): LibState {
  let s = libs.get(lib);
  if (!s) {
    s = {
      items: [],
      hay: new Map(),
      byId: new Map(),
      fetchedAt: 0,
      note: null,
      error: null,
      loading: false,
      loaded: false,
      states: {},
      search: "",
      kind: "all",
      have: "all",
      license: "commercial",
      limit: PAGE,
      starting: new Set(),
    };
    libs.set(lib, s);
  }
  return s;
}

const isShown = (lib: LibraryKey) => current?.lib === lib;

/** A library's items or states changed: redraw whichever view shows it. */
function changed(lib: LibraryKey, whole = false) {
  if (isShown(lib)) (whole ? draw : drawTable)();
  outside?.redraw();
}

function loadShared(then: () => void) {
  if (shared.folder !== undefined) return;
  void Promise.all([api.getFreeLibrary(), api.getFreeSize()]).then(([folder, size]) => {
    shared.folder = folder;
    shared.size = size;
    then();
  });
}

export function renderFreeTab(lib: LibraryKey, host: HTMLElement, toast: (m: string) => void): void {
  current = { lib, host, toast };
  const s = libState(lib);
  draw();
  loadShared(() => isShown(lib) && draw());
  if (!s.loaded && !s.loading) void load(lib, false);
  else void loadStates(lib);
}

/** The All tab registers while it's shown (null when it's hidden). */
export function setFreeObserver(o: { redraw: () => void; toast: (m: string) => void } | null): void {
  outside = o;
}

/** Loads a library's catalog and states for the All tab, as its own tab would. */
export function ensureFreeLoaded(lib: LibraryKey): void {
  const s = libState(lib);
  loadShared(() => outside?.redraw());
  if (!s.loaded && !s.loading) void load(lib, false);
  else void loadStates(lib);
}

export const freeItem = (lib: LibraryKey, id: string): CatalogItem | undefined => libState(lib).byId.get(id);
export const freeLoadError = (lib: LibraryKey): string | null => libState(lib).error;
export const freeLoaded = (lib: LibraryKey): boolean => libState(lib).loaded;
export const freeCount = (lib: LibraryKey): number => libState(lib).items.length;
export const freeDone = (lib: LibraryKey, id: string): boolean =>
  (libState(lib).states[id]?.complete.length ?? 0) > 0;

/** A row for the All tab: the library's own row, with the library named in its subtitle. */
export function freeRow(lib: LibraryKey, item: CatalogItem): HTMLTableRowElement {
  return row(lib, libState(lib), item, true);
}

/** Another tab (Fab) took the view: late catalog loads must not draw over it. */
export function hideFreeTab(): void {
  current = null;
  tableHost = null;
  countLabel = null;
}

/** A free-library download ended: re-read what's on disk for the tab on screen. */
export function onFreeJobEnded(): void {
  // Other tabs re-read their states when they're shown again; the All tab shows both libraries.
  if (outside) for (const lib of libs.keys()) void loadStates(lib);
  else if (current) void loadStates(current.lib);
}

/** Loads the catalog. `quiet` refreshes in the background, keeping the list on screen meanwhile. */
async function load(lib: LibraryKey, refresh: boolean, quiet = false) {
  const s = libState(lib);
  if (!quiet) {
    s.loading = true;
    s.error = null;
    changed(lib, true);
  }
  let stale = false;
  try {
    const v = await api.getCatalog(lib, refresh);
    stale = v.stale;
    s.items = v.items.sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: "base", numeric: true }));
    s.byId = new Map(v.items.map((i) => [i.id, i]));
    s.hay = new Map(
      v.items.map((i) => [i.id, [i.title, i.id, ...i.tags, ...i.categories].join(" ").toLowerCase()]),
    );
    s.fetchedAt = v.fetchedAt;
    s.note = v.note;
    s.loaded = true;
  } catch (e) {
    if (quiet) s.note = `Couldn't refresh: ${e}`;
    else s.error = String(e);
  } finally {
    s.loading = false;
  }
  await loadStates(lib, false);
  changed(lib, true);
  if (stale) void load(lib, true, true);
}

async function loadStates(lib: LibraryKey, redraw = true) {
  const s = libState(lib);
  try {
    s.states = await api.getFreeStates(lib);
  } catch {
    // the folder may be unreachable (unplugged drive): show no ✔ rather than an error
    s.states = {};
  }
  if (redraw) changed(lib);
}

let addHandler: ((lib: LibraryKey, item: CatalogItem) => void) | null = null;

/** What "Add to project" on a free row does (set by the app shell). */
export function setFreeAddHandler(fn: (lib: LibraryKey, item: CatalogItem) => void): void {
  addHandler = fn;
}

/** Asks for the free-library folder; true when one was chosen. */
export function chooseFreeFolder(): Promise<boolean> {
  return chooseFolder();
}

async function chooseFolder(): Promise<boolean> {
  const dir = await open({ directory: true, title: "Folder for free-library downloads" });
  if (typeof dir !== "string") return false;
  await api.setFreeLibrary(dir);
  shared.folder = dir;
  if (current) {
    await loadStates(current.lib, false);
    draw();
  }
  if (outside) for (const lib of libs.keys()) await loadStates(lib);
  return true;
}

async function download(lib: LibraryKey, item: CatalogItem, retried = false): Promise<void> {
  const s = libState(lib);
  const toast = current?.toast ?? outside?.toast ?? (() => {});
  s.starting.add(item.id);
  changed(lib);
  try {
    const r = await api.startFreeDownload(lib, item.id, shared.size);
    if (r === "noFolder" && !retried) {
      s.starting.delete(item.id);
      if (await chooseFolder()) return download(lib, item, true);
    } else if (r === "alreadyComplete") {
      const done = s.states[item.id]?.complete ?? [];
      toast(`Already downloaded at ${done.includes(shared.size) ? shared.size : done.join(", ") || shared.size}.`);
    } else if (r === "alreadyQueued") {
      toast("Already in the queue.");
    }
  } catch (e) {
    toast(`Could not download ${item.title}: ${e}`);
  } finally {
    s.starting.delete(item.id);
    changed(lib);
  }
}

function licenseOk(s: LibState, i: CatalogItem): boolean {
  if (s.license === "all") return true;
  if (s.license === "commercialAll") return i.license.commercial;
  return i.license.slug === "cc0" || i.license.slug === "by";
}

function visible(s: LibState): CatalogItem[] {
  const words = s.search.toLowerCase().split(/\s+/).filter(Boolean);
  return s.items.filter((i) => {
    if (s.kind !== "all" && i.kind !== s.kind) return false;
    if (!licenseOk(s, i)) return false;
    const done = (s.states[i.id]?.complete.length ?? 0) > 0;
    if (s.have === "downloaded" && !done) return false;
    if (s.have === "missing" && done) return false;
    const hay = s.hay.get(i.id) ?? "";
    return words.every((w) => hay.includes(w));
  });
}

function fmtAge(secs: number): string {
  if (!secs) return "";
  const mins = Math.round((Date.now() / 1000 - secs) / 60);
  if (mins < 2) return "updated just now";
  if (mins < 120) return `updated ${mins} min ago`;
  const hours = Math.round(mins / 60);
  return hours < 48 ? `updated ${hours} h ago` : `updated ${Math.round(hours / 24)} days ago`;
}

function draw() {
  if (!current) return;
  const { lib, host } = current;
  const s = libState(lib);
  // Keep letters typed within the search debounce when a redraw lands in between.
  const typing = host.querySelector<HTMLInputElement>("input.search");
  if (typing && document.activeElement === typing) s.search = typing.value;

  const search = el("input", {
    type: "search",
    placeholder: lib === "polyhaven" ? "Search Poly Haven…" : "Search ambientCG…",
    value: s.search,
    className: "search",
  });
  let t: number | undefined;
  search.oninput = () => {
    clearTimeout(t);
    t = window.setTimeout(() => {
      s.search = search.value;
      s.limit = PAGE;
      drawTable();
    }, 100);
  };
  const kinds = (Object.keys(KIND_LABEL) as AssetKind[]).filter((k) => s.items.some((i) => i.kind === k));
  const chip = (on: boolean, label: string, onclick: () => void) =>
    el("button", { className: `chip ${on ? "on" : ""}`, textContent: label, onclick });
  const kindChips = [
    chip(s.kind === "all", "All", () => ((s.kind = "all"), (s.limit = PAGE), draw())),
    ...kinds.map((k) => chip(s.kind === k, KIND_LABEL[k], () => ((s.kind = k), (s.limit = PAGE), draw()))),
  ];
  const haveSel = el("select", { title: "Show" });
  for (const [v, label] of [
    ["all", "All"],
    ["downloaded", "Downloaded"],
    ["missing", "Missing"],
  ])
    haveSel.append(el("option", { value: v, textContent: label }));
  haveSel.value = s.have;
  haveSel.onchange = () => {
    s.have = haveSel.value as Have;
    s.limit = PAGE;
    drawTable();
  };
  const sizeSel = el("select", { title: "Texture size to download" });
  for (const z of SIZES) sizeSel.append(el("option", { value: z, textContent: z }));
  sizeSel.value = shared.size;
  sizeSel.onchange = () => {
    shared.size = sizeSel.value;
    void api.setFreeSize(sizeSel.value).catch(() => {});
  };
  const licSel = el("select", { title: "License" });
  for (const [v, label] of [
    ["commercial", "Commercial use"],
    ["commercialAll", "Commercial incl. share-alike / no-derivatives"],
    ["all", "All licenses"],
  ])
    licSel.append(el("option", { value: v, textContent: label }));
  licSel.value = s.license;
  licSel.onchange = () => {
    s.license = licSel.value as LicenseFilter;
    s.limit = PAGE;
    drawTable();
  };
  countLabel = el("span", { className: "count" });
  tableHost = el("div", { className: "table-host" });

  const credit =
    lib === "polyhaven"
      ? el(
          "span",
          { className: "credit" },
          "Powered by ",
          el("a", { href: "#", textContent: "Poly Haven", onclick: (e: Event) => (e.preventDefault(), void openUrl("https://polyhaven.com")) }),
        )
      : el(
          "span",
          { className: "credit" },
          "Assets from ",
          el("a", { href: "#", textContent: "ambientCG.com", onclick: (e: Event) => (e.preventDefault(), void openUrl("https://ambientcg.com")) }),
          " (CC0)",
        );

  host.replaceChildren(
    el(
      "header",
      {},
      el(
        "div",
        { className: "vault" },
        el("span", { className: "label", textContent: "Library folder" }),
        el("span", {
          className: "path",
          textContent: shared.folder === undefined ? "…" : (shared.folder ?? "not set — asked on the first download"),
        }),
        el("button", { textContent: "Change", onclick: () => void chooseFolder() }),
      ),
      el(
        "div",
        { className: "user" },
        el("span", { className: "muted", textContent: s.loading ? "" : fmtAge(s.fetchedAt) }),
        el("button", {
          textContent: s.loading ? "Loading…" : "Refresh",
          disabled: s.loading,
          onclick: () => void load(lib, true),
        }),
      ),
    ),
    el(
      "div",
      { className: "toolbar wrap" },
      search,
      ...kindChips,
      haveSel,
      el("label", { className: "muted" }, "Size ", sizeSel),
      licSel,
      countLabel,
    ),
    s.note ? el("div", { className: "banner error", textContent: `${s.note}. Showing the saved list.` }) : "",
    s.error ? el("div", { className: "banner error", textContent: s.error }) : "",
    tableHost,
    el("footer", {}, credit),
  );
  drawTable();
  search.focus();
}

function drawTable() {
  if (!current || !tableHost || !countLabel) return;
  const s = libState(current.lib);
  const lib = current.lib;
  if (s.loading && !s.loaded) {
    countLabel.textContent = "";
    tableHost.replaceChildren(el("p", { className: "empty", textContent: "Loading the catalog… (the first time takes a few seconds)" }));
    return;
  }
  const items = visible(s);
  countLabel.textContent = `${items.length} of ${s.items.length} assets`;
  if (!items.length) {
    tableHost.replaceChildren(
      el("p", { className: "empty", textContent: s.items.length ? "Nothing matches." : s.error ? "" : "No assets." }),
    );
    return;
  }
  const keepScroll = tableHost.scrollTop;
  const tbody = el("tbody", {}, ...items.slice(0, s.limit).map((i) => row(lib, s, i)));
  const more =
    items.length > s.limit
      ? el("button", {
          className: "more",
          textContent: `Show more (${items.length - s.limit} left)`,
          onclick: () => {
            s.limit += PAGE;
            drawTable();
          },
        })
      : "";
  tableHost.replaceChildren(
    el(
      "table",
      {},
      el(
        "thead",
        {},
        el(
          "tr",
          {},
          el("th", {}),
          el("th", {}),
          el("th", { textContent: "Title" }),
          el("th", { textContent: "Type" }),
          el("th", { textContent: "License" }),
          el("th", {}),
        ),
      ),
      tbody,
    ),
    more,
  );
  tableHost.scrollTop = keepScroll;
}

function row(lib: LibraryKey, s: LibState, i: CatalogItem, inAll = false): HTMLTableRowElement {
  const st = s.states[i.id];
  const done = st?.complete ?? [];
  const partial = st?.incomplete ?? [];
  const check = done.length
    ? el("td", { className: "check", textContent: "✔", title: `Downloaded: ${done.join(", ")}` })
    : partial.length
      ? el("td", { className: "check partial", textContent: "◐", title: `Unfinished: ${partial.join(", ")}` })
      : el("td", { className: "check" });
  const thumb = i.thumbnail
    ? el("img", { src: i.thumbnail, loading: "lazy", className: "thumb", alt: "" })
    : el("div", { className: "thumb" });
  const tags = (i.categories.length ? i.categories : i.tags).slice(0, 3).join(", ");
  const words = inAll ? [LIB_NAME[lib], tags].filter(Boolean).join(" · ") : tags;
  const title = el(
    "td",
    { className: "title" },
    el("a", {
      href: "#",
      textContent: i.title,
      title: `Open on ${lib === "polyhaven" ? "polyhaven.com" : "ambientcg.com"}`,
      onclick: (e: Event) => {
        e.preventDefault();
        void openUrl(i.pageUrl);
      },
    }),
    done.length ? el("span", { className: "ver-badge", textContent: done.join(" · ") }) : "",
    words ? el("div", { className: "muted small", textContent: words }) : "",
  );
  const badge = el("span", {
    className: `lic ${i.license.commercial ? "" : "warn"}`,
    textContent: i.license.label,
    title: i.license.attribution ? "Credit the author" : "No credit required",
  });
  const starting = s.starting.has(i.id);
  const btn = el("button", {
    textContent: starting ? "…" : "Download",
    disabled: starting,
    title: `Download at ${shared.size} (or the largest size below it)`,
    onclick: () => void download(lib, i),
  });
  const add = el("button", {
    textContent: "Add to project",
    title: "Copy into an Unreal, Unity or Godot project (downloads first if needed)",
    onclick: () => addHandler?.(lib, i),
  });
  return el(
    "tr",
    {},
    check,
    el("td", {}, thumb),
    title,
    el("td", { className: "muted", textContent: KIND_ONE[i.kind] }),
    el("td", {}, badge),
    el("td", {}, el("div", { className: "actions" }, btn, add)),
  );
}
