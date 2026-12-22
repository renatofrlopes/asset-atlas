# MCP phase 4: bridge and setup

**Spec:** `docs/superpowers/specs/2026-12-22-mcp-server-design.md`

**Goal:** agents that start MCP servers as a command can use the library, without a token in their settings
and without the user having to open the app first.

## Changes

1. **Bridge (`mcp/bridge.rs`).** `<app> --mcp` serves MCP over stdin and stdout. It answers the introduction
   and the tool list itself and sends calls to the app with the port and token from `mcp.json`, read each time.
2. **Starting the app.** Only when a call needs it and agent access is on. On Windows through Explorer and on
   macOS through `open`, so the app doesn't run as a part of the agent.
3. **Agents dialog.** Shows the command first, the address and token under **Connect by address instead**.
4. **README.** Setup for common agents.

## Check by hand

- [ ] Windows: with the app closed, ask an agent for "Asset Atlas status". The app opens and answers.
- [ ] The same from Claude Desktop, then change a setting in the app and restart it: the setting is kept.
- [ ] Close the app during an agent's work: it stays closed and the agent says so.
- [ ] Install an update while an agent is connected.
- [ ] macOS: the same first check with the app in Applications.
