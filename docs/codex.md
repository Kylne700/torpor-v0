# Codex Setup

Torpor can be used with Codex in two ways:

- as a wrapped CLI session through `torpor run codex`
- as a stdio MCP server plus a Codex skill command surface

## Install Torpor

```bash
cargo install --path . --locked
torpor --help
```

## Register The MCP Server

```bash
codex mcp add torpor -- torpor mcp
codex mcp list
```

## Install The Skill

```bash
mkdir -p ~/.codex/skills
cp -R plugins/torpor/skills/torpor ~/.codex/skills/torpor
```

Inside Codex, use:

```text
$torpor setup
$torpor status
$torpor done implemented the requested change
$torpor checkpoints
$torpor verify
```

## Wrapped Session Mode

```bash
torpor run codex
```

This starts Codex through Torpor's PTY wrapper and records a local JSON Lines transcript under the active branch's `sessions/` directory.

## Safety Notes

`$torpor done` should only be used when a task is actually finished.

Travel restores project files, so direct travel requests should be explicit and confirmed.
