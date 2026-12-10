// Fab store pieces shared by the All tab: the first-use notice and store result rows.
// The store is reached through fab.com's own website (unofficial), from a hidden fab.com page.
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type StoreListing } from "./api";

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

/** A store result row: thumbnail, title and seller, type, price, and a link to fab.com. */
export function storeRow(l: StoreListing): HTMLTableRowElement {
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
    el("td", {}, el("div", { className: "actions" }, el("button", { textContent: "Open on fab.com", onclick: () => open() }))),
  );
}
