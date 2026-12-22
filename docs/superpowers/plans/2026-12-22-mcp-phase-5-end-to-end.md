# MCP phase 5: end to end with Unreal

**Spec:** `docs/superpowers/specs/2026-12-22-mcp-server-design.md`

**Goal:** an agent with both Asset Atlas and an Unreal MCP server finds an asset, adds it to a project and
places it in a level.

## What was run (2026-12-22, Windows 11, UE 5.9)

A Claude Code agent with only Asset Atlas (`--mcp`) and Epic's Unreal MCP plugin, on an empty 5.9 project with
the editor running without graphics. It added a Fab pack (a 5.8 build), a Poly Haven model and an ambientCG
texture set, imported the model and textures, placed both meshes in a new level and saved. The saved level was
then checked in a new Unreal process.

## What it showed

- Epic's server has what's needed: `ImportFile` for static meshes and textures, `CreateLevel`,
  `AddToSceneFromAsset`, `SaveAsset` and `SaveCurrentLevel`.
- Its static mesh import linked only the bark's normal and roughness maps. The agent imported and connected the
  colour and opacity maps itself.
- The agent took a converted normal map for an OpenGL one, because models keep their textures' names.

## Changes

1. **`list_asset_files`** says so (`importNote`) when a project's normal maps are named for the other style.
2. **`get_jobs`** gives a free asset's texture size as `size`, no longer as `engineVersion`.
3. **README.** How to use Asset Atlas with Unreal's own MCP server.

## Check by hand

- [ ] The same in an editor with graphics: how the level looks, and whether Unreal's own import prompt appears.
