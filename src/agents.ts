// Agent access: the switch for the MCP server AI agents connect to, and how to set a client up.
import { api, type AgentsView } from "./api";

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
const clientConfig = (v: AgentsView) =>
  JSON.stringify(
    { mcpServers: { "asset-atlas": { type: "http", url: v.url, headers: { Authorization: `Bearer ${v.token}` } } } },
    null,
    2,
  );

const claudeCommand = (v: AgentsView) =>
  `claude mcp add --transport http asset-atlas ${v.url} --header "Authorization: Bearer ${v.token}"`;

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
      draw({ enabled: false, url: null, token: null, ...now, error: String(e) });
    }
  };

  const draw = (v: AgentsView) => {
    changed(v.url !== null);
    const box = el("input", { type: "checkbox", checked: v.enabled });
    box.onchange = () => void run(() => api.setAgents(box.checked));
    const parts: Node[] = [
      el("label", { className: "switch" }, box, "Let AI agents look at my library"),
      el("p", {
        className: "hint",
        textContent:
          "Agents on this computer can then search your Fab library and the free libraries, and see your projects " +
          "and downloads. They can't download, add or change anything.",
      }),
    ];
    if (v.error) parts.push(el("p", { className: "error", textContent: v.error }));
    if (v.url) {
      const fresh = el("button", { textContent: "New token" });
      fresh.onclick = () => void run(api.newAgentToken);
      parts.push(
        el("p", { textContent: "To connect an agent, add this to its MCP settings. Asset Atlas has to be open." }),
        copyBox("MCP settings", clientConfig(v), 13),
        copyBox("Claude Code command", claudeCommand(v), 3),
        el(
          "div",
          { className: "row token-row" },
          fresh,
          el("span", {
            className: "hint",
            textContent: "The token is a password for your library. A new one disconnects every agent set up so far.",
          }),
        ),
      );
    }
    body.replaceChildren(...parts);
  };

  dlg.addEventListener("close", () => dlg.remove());
  document.body.append(dlg);
  dlg.showModal();
  await run(api.getAgents);
}
