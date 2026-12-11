// Fab store pieces shared by the All tab: the first-use notice and store result rows.
// The store is reached through fab.com's own website (unofficial), from a hidden fab.com page.
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type PicksView, type StoreListing } from "./api";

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

const NOTICE =
  "Fab store search and claiming free listings work by using fab.com's website from inside the app, the " +
  "same way your browser does. This isn't an official Epic API: it can stop working whenever Fab changes " +
  "its site, and Fab may limit or block heavy use. You'll sign in to fab.com in its own window; the app " +
  "never sees your password.";

/** True once the user has accepted the fab.com notice; asks (once per answer) if not. */
export async function ensureAccepted(): Promise<boolean> {
  if ((await api.getFabStore()) === "accepted") return true;
  const ok = await new Promise<boolean>((resolve) => {
    const dlg = el("dialog", { className: "report" });
    let result = false;
    const done = (v: boolean) => {
      result = v;
      dlg.close();
    };
    dlg.append(
      el("h2", { textContent: "Use fab.com from the app?" }),
      el("p", { textContent: NOTICE }),
      el(
        "div",
        { className: "row end" },
        el("button", { className: "primary", textContent: "Use fab.com", onclick: () => done(true) }),
        el("button", { textContent: "Not now", onclick: () => done(false) }),
      ),
    );
    dlg.addEventListener("close", () => {
      dlg.remove();
      resolve(result);
    });
    document.body.append(dlg);
    dlg.showModal();
  });
  await api.setFabStore(ok);
  return ok;
}

/** Asks before claiming every free result of a search. */
export async function confirmClaimAll(query: string): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const dlg = el("dialog", { className: "report" });
    let result = false;
    const done = (v: boolean) => {
      result = v;
      dlg.close();
    };
    dlg.append(
      el("h2", { textContent: `Claim all free results for "${query}"?` }),
      el("p", {
        textContent:
          "The app goes through fab.com's free Unreal Engine results for this search (up to 500) and adds " +
          "each one you don't own to your Fab library, 2 seconds apart. It stops if fab.com starts limiting " +
          "requests. You can cancel it in the downloads panel.",
      }),
      el(
        "div",
        { className: "row end" },
        el("button", { className: "primary", textContent: "Claim all", onclick: () => done(true) }),
        el("button", { textContent: "Cancel", onclick: () => done(false) }),
      ),
    );
    dlg.addEventListener("close", () => {
      dlg.remove();
      resolve(result);
    });
    document.body.append(dlg);
    dlg.showModal();
  });
}

function endsText(iso: string | null): string {
  if (!iso) return "Free for a limited time.";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "Free for a limited time.";
  const when = d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  return `Free until ${when}.`;
}

/** The "Free this period" dialog: Fab's limited-time free listings and whether you own them. */
export async function showFreePicks(toast: (m: string) => void): Promise<void> {
  if (!(await ensureAccepted())) return;
  const dlg = el("dialog", { className: "report picks" });
  const body = el("div", {}, el("p", { className: "muted", textContent: "Asking fab.com…" }));
  dlg.append(
    el("h2", { textContent: "Free this period" }),
    body,
    el(
      "div",
      { className: "row end" },
      el("button", { textContent: "Check again", onclick: () => void load(true) }),
      el("button", { className: "primary", textContent: "Close", onclick: () => dlg.close() }),
    ),
  );
  dlg.addEventListener("close", () => dlg.remove());
  document.body.append(dlg);
  dlg.showModal();

  async function load(refresh: boolean) {
    body.replaceChildren(el("p", { className: "muted", textContent: "Asking fab.com…" }));
    let v: PicksView;
    try {
      v = await api.freePicks(refresh);
    } catch (e) {
      body.replaceChildren(el("p", { className: "error", textContent: `Couldn't ask fab.com: ${e}` }));
      return;
    }
    body.replaceChildren(...picksBody(v, toast));
  }
  await load(false);
}

function picksBody(v: PicksView, toast: (m: string) => void): Node[] {
  if (!v.picks.length) return [el("p", { className: "muted", textContent: "fab.com has no limited-time free listings right now." })];
  const owned = v.owned ? new Set(v.owned) : null;
  const rows = v.picks.map((p) => {
    const state = !p.unreal
      ? "Not for Unreal"
      : owned === null
        ? ""
        : owned.has(p.uid)
          ? "In your library"
          : "Not claimed";
    const thumb = p.thumbnail
      ? el("img", { src: p.thumbnail, loading: "lazy", className: "thumb", alt: "" })
      : el("div", { className: "thumb" });
    return el(
      "tr",
      { className: p.unreal ? "" : "dim" },
      el("td", {}, thumb),
      el(
        "td",
        { className: "title" },
        el("div", { textContent: p.title }),
        el("div", { className: "muted small", textContent: `${p.seller}${p.price ? ` · normally ${p.price}` : ""}` }),
      ),
      el("td", { className: state === "In your library" ? "good nowrap" : "muted nowrap", textContent: state }),
      el(
        "td",
        { className: "nowrap" },
        el("button", {
          textContent: "Open on fab.com",
          onclick: () => void openUrl(p.url).catch((e) => toast(`Couldn't open the link: ${e}`)),
        }),
      ),
    );
  });
  return [
    el("p", { textContent: endsText(v.ends) }),
    el("p", {
      className: "muted small",
      textContent:
        owned === null
          ? "Sign in to fab.com in the app (Fab store, All tab) to see which ones you already have. Claim them on fab.com: Fab doesn't let apps claim limited-time listings."
          : "Claim them on fab.com: Fab doesn't let apps claim limited-time listings.",
    }),
    el("div", { className: "report-list" }, el("table", {}, el("tbody", {}, ...rows))),
  ];
}

const TYPE_LABEL: Record<string, string> = {
  "3d-model": "3D model",
  material: "Material",
  "environment": "Environment",
  "tool-and-plugin": "Tool / plugin",
  "game-system": "Game system",
  "game-template": "Game template",
  animation: "Animation",
  audio: "Audio",
  "vfx": "VFX",
  "hdri": "HDRI",
  "smart-asset": "Smart asset",
  "ui": "UI",
};

export interface RowOpts {
  /** The fab.com account owns it already. */
  owned: boolean;
  /** fab.com is signed in, so it can be claimed from here. */
  signedIn: boolean;
  /** A claim run for it is queued or running. */
  claiming: boolean;
}

/** Claims one listing (queued like a download). */
export async function claimOne(l: StoreListing, toast: (m: string) => void): Promise<void> {
  try {
    const ok = await api.startClaim([{ uid: l.uid, title: l.title }], null);
    if (!ok) toast("Already claiming that.");
  } catch (e) {
    toast(`Could not claim: ${e}`);
  }
}

/** A store result row: thumbnail, title and seller, type, price, Claim (free ones), and a link to fab.com. */
export function storeRow(l: StoreListing, o: RowOpts, toast: (m: string) => void): HTMLTableRowElement {
  const open = (e?: Event) => {
    e?.preventDefault();
    void openUrl(l.url);
  };
  const thumb = l.thumbnail
    ? el("img", { src: l.thumbnail, loading: "lazy", className: "thumb", alt: "" })
    : el("div", { className: "thumb" });
  return el(
    "tr",
    {},
    el("td", { className: "check" }),
    el("td", {}, thumb),
    el(
      "td",
      { className: "title" },
      el("a", { href: "#", textContent: l.title, title: "Open on fab.com", onclick: open }),
      el("div", { className: "muted small", textContent: `Fab store · ${l.seller}` }),
    ),
    el("td", { className: "muted nowrap", textContent: TYPE_LABEL[l.listingType] ?? l.listingType }),
    el("td", {}, el("span", { className: "lic", textContent: l.free ? "Free" : (l.price ?? "Paid") })),
    el(
      "td",
      {},
      el(
        "div",
        { className: "actions" },
        l.free && o.owned && el("span", { className: "muted small", textContent: "In your library" }),
        l.free &&
          !o.owned &&
          o.signedIn &&
          el("button", {
            className: "primary",
            textContent: o.claiming ? "Claiming…" : "Claim",
            disabled: o.claiming,
            title: "Add it to your Fab library for free",
            onclick: () => void claimOne(l, toast),
          }),
        el("button", { textContent: "Open on fab.com", onclick: () => open() }),
      ),
    ),
  );
}
