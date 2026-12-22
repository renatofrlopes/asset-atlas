// Agent access: the switch for the MCP server AI agents connect to, and how to set a client up.
import { api, type AgentsView, type ApprovalRequest } from "./api";

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<HTMLElementTagNameMap[K]> = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  Object.assign(e, props);
  e.append(...children);
  return e;
}

/** The entry most MCP clients take in their settings file. */
const settings = (server: object) => JSON.stringify({ mcpServers: { "asset-atlas": server } }, null, 2);

/** Agents run the app itself as a command; it reads the address and token on its own. */
const commandSettings = (command: string) => settings({ command, args: ["--mcp"] });
const commandForClaude = (command: string) => `claude mcp add --scope user asset-atlas -- "${command}" --mcp`;

const addressSettings = (v: AgentsView) =>
  settings({ type: "http", url: v.url, headers: { Authorization: `Bearer ${v.token}` } });
const addressForClaude = (v: AgentsView) =>
  `claude mcp add --scope user --transport http asset-atlas ${v.url} --header "Authorization: Bearer ${v.token}"`;

/** Text to copy: read-only, with a Copy button. */
function copyBox(label: string, text: string, rows: number) {
  const area = el("textarea", { readOnly: true, value: text, rows, spellcheck: false });
  area.setAttribute("aria-label", label);
  const button = el("button", { textContent: "Copy" });
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      area.select();
      document.execCommand("copy");
    }
    button.textContent = "Copied";
    window.setTimeout(() => (button.textContent = "Copy"), 1500);
  };
  return el("div", { className: "copy-box" }, el("div", { className: "row copy-head" }, el("span", { textContent: label }), button), area);
}

/** Opens the Agents dialog. `changed` hears whether agents can connect. */
export async function showAgents(changed: (on: boolean) => void) {
  const body = el("div");
  const dlg = el(
    "dialog",
    { className: "report agents" },
    el("h2", { textContent: "AI agents" }),
    body,
    el("div", { className: "row end" }, el("button", { className: "primary", textContent: "Close", onclick: () => dlg.close() })),
  );

  const run = async (work: () => Promise<AgentsView>) => {
    body.querySelectorAll<HTMLInputElement | HTMLButtonElement>("input, button").forEach((b) => (b.disabled = true));
    try {
      draw(await work());
    } catch (e) {
      const now = await api.getAgents().catch(() => null);
      draw({ enabled: false, canChange: false, command: null, url: null, token: null, ...now, error: String(e) });
    }
  };

  const draw = (v: AgentsView) => {
    const wasOpen = body.querySelector("details")?.open ?? false;
    changed(v.url !== null);
    const box = el("input", { type: "checkbox", checked: v.enabled });
    box.onchange = () => void run(() => api.setAgents(box.checked));
    const parts: Node[] = [
      el("label", { className: "switch" }, box, "Let AI agents look at my library"),
      el("p", {
        className: "hint",
        textContent:
          "Agents on this computer can then search your Fab library and the free libraries, and see your projects " +
          "and downloads.",
      }),
    ];
    if (v.enabled) {
      const change = el("input", { type: "checkbox", checked: v.canChange });
      change.onchange = () => void run(() => api.setAgentsChange(change.checked));
      parts.push(
        el("label", { className: "switch" }, change, "Let them download assets and add them to my projects"),
        el("p", {
          className: "hint",
          textContent:
            "Only to projects in this app's list, and never replacing files that differ. Downloads over 10 GB ask you " +
            "first. Everything shows in the downloads panel, where you can cancel it.",
        }),
      );
    }
    if (v.error) parts.push(el("p", { className: "error", textContent: v.error }));
    if (v.url) {
      const fresh = el("button", { textContent: "New token" });
      fresh.onclick = () => void run(api.newAgentToken);
      const byAddress = [
        copyBox("MCP settings", addressSettings(v), 11),
        copyBox("Claude Code command", addressForClaude(v), 3),
        el(
          "div",
          { className: "row token-row" },
          fresh,
          el("span", {
            className: "hint",
            textContent: "The token is a password for your library. A new one disconnects every agent that uses the old one.",
          }),
        ),
      ];
      if (v.command) {
        parts.push(
          el("p", {
            textContent: "To connect an agent, add this to its MCP settings. The agent opens Asset Atlas when it needs it.",
          }),
          copyBox("MCP settings", commandSettings(v.command), 11),
          copyBox("Claude Code command", commandForClaude(v.command), 2),
          el("details", { open: wasOpen }, el("summary", { textContent: "Connect by address instead" }), ...byAddress),
        );
      } else {
        parts.push(
          el("p", { textContent: "To connect an agent, add this to its MCP settings. Asset Atlas has to be open." }),
          ...byAddress,
        );
      }
    }
    body.replaceChildren(...parts);
  };

  dlg.addEventListener("close", () => dlg.remove());
  document.body.append(dlg);
  dlg.showModal();
  await run(api.getAgents);
}

// ───────────── approvals ─────────────

const gb = (n: number) => `${(n / 1024 ** 3).toFixed(1)} GB`;
const size = (n: number) => (n >= 1024 ** 3 ? gb(n) : `${Math.max(1, Math.round(n / 1024 ** 2))} MB`);

/** Asks about one download. Closing the dialog another way means no. */
function askApproval(r: ApprovalRequest): { answer: Promise<boolean>; close: () => void } {
  let allow = false;
  const no = el("button", { textContent: "Don't allow", onclick: () => dlg.close() });
  const yes = el("button", {
    className: "primary",
    textContent: "Allow",
    onclick: () => {
      allow = true;
      dlg.close();
    },
  });
  const total = r.sizeIncomplete ? (r.totalBytes ? `at least ${gb(r.totalBytes)}` : "an unknown amount") : gb(r.totalBytes);
  const rows = r.assets.map((a) =>
    el("tr", {}, el("td", { textContent: a.title }), el("td", { className: "num", textContent: a.bytes === null ? "Size unknown" : size(a.bytes) })),
  );
  const dlg = el(
    "dialog",
    { className: "report agents" },
    el("h2", { textContent: `An AI agent wants to download ${total}` }),
    el("p", { textContent: r.project ? `The assets then go into your project ${r.project}.` : "The assets go into your download folders." }),
    el("div", { className: "report-list" }, el("table", {}, el("tbody", {}, ...rows))),
    el("div", { className: "row end" }, no, yes),
  );
  const answer = new Promise<boolean>((resolve) =>
    dlg.addEventListener("close", () => {
      dlg.remove();
      resolve(allow);
    }),
  );
  document.body.append(dlg);
  dlg.showModal();
  return { answer, close: () => dlg.close() };
}

let open: { id: string; close: () => void } | null = null;

/** Shows the waiting downloads one after another. Call again whenever they may have changed. */
export async function checkApprovals(toast: (msg: string) => void) {
  const waiting = await api.getApprovals().catch(() => []);
  if (open) {
    // Answered elsewhere, e.g. by switching changes off.
    if (!waiting.some((r) => r.id === open?.id)) open.close();
    return;
  }
  const next = waiting[0];
  if (!next) return;
  const shown = askApproval(next);
  open = { id: next.id, close: shown.close };
  const allow = await shown.answer;
  open = null;
  const still = await api.getApprovals().catch(() => []);
  if (still.some((r) => r.id === next.id)) {
    try {
      await api.answerApproval(next.id, allow);
    } catch (e) {
      toast(String(e));
      return;
    }
  }
  await checkApprovals(toast);
}
