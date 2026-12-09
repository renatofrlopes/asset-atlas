// Automatic updates: check GitHub Releases at startup and offer a bar to install the new version.
// Nothing installs without the user clicking, and never while downloads or copies are running.
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

type Hooks = {
  /** True while a download or copy is running (installing restarts the app). */
  busy: () => boolean;
  toast: (msg: string) => void;
};

let host: HTMLElement;
let hooks: Hooks;

export async function startUpdateCheck(h: Hooks) {
  hooks = h;
  host = document.createElement("div");
  host.className = "update-host";
  document.getElementById("app")!.before(host);
  let update: Update | null = null;
  try {
    update = await check();
  } catch (e) {
    // Offline, GitHub unreachable, or a dev build: updates are optional, so stay quiet.
    console.warn("Update check failed:", e);
  }
  if (update) showAvailable(update);
}

function bar(text: string, ...buttons: HTMLButtonElement[]) {
  const b = document.createElement("div");
  b.className = "banner update";
  const t = document.createElement("span");
  t.textContent = text;
  b.append(t, ...buttons);
  host.replaceChildren(b);
}

function button(text: string, onclick: () => void, primary = false) {
  const b = document.createElement("button");
  b.textContent = text;
  if (primary) b.className = "primary";
  b.onclick = onclick;
  return b;
}

function showAvailable(update: Update) {
  bar(
    `Version ${update.version} is available.`,
    button("Install and restart", () => install(update), true),
    button("Later", () => host.replaceChildren()),
  );
}

async function install(update: Update) {
  if (hooks.busy()) {
    hooks.toast("Finish or cancel your downloads first, then install the update.");
    return;
  }
  let total = 0;
  let got = 0;
  bar(`Downloading version ${update.version}…`);
  try {
    await update.downloadAndInstall((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength ?? 0;
      else if (ev.event === "Progress") {
        got += ev.data.chunkLength;
        if (total) bar(`Downloading version ${update.version}… ${Math.floor((got * 100) / total)}%`);
      } else if (ev.event === "Finished") bar(`Installing version ${update.version}…`);
    });
    await relaunch();
  } catch (e) {
    bar(
      `Couldn't install version ${update.version}: ${e}`,
      button("Try again", () => install(update), true),
      button("Later", () => host.replaceChildren()),
    );
  }
}
