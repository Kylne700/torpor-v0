# Claude Code Setup

Torpor can be used with Claude Code in two ways:

- as a wrapped CLI session through `torpor run claude`
- as a stdio MCP server plus the bundled Claude Code plugin metadata

## Install Torpor

```bash
cargo install --path . --locked
torpor --help
```

## Plugin Flow

Validate the bundled plugin metadata:

```bash
claude plugin validate plugins/torpor
```

Load the plugin while developing from this checkout:

```bash
claude --plugin-dir plugins/torpor
```

Inside Claude Code, use:

```text
/torpor:torpor setup
/torpor:torpor status
/torpor:torpor done implemented the requested change
/torpor:torpor checkpoints
/torpor:torpor verify
```

## MCP-Only Flow

```bash
claude mcp add torpor -- torpor mcp
```

## Wrapped Session Mode

```bash
torpor run claude
```

This starts Claude Code through Torpor's PTY wrapper and records a local JSON Lines transcript under the active branch's `sessions/` directory.

## Safety Notes

`/torpor:torpor done` should only be used when a task is actually finished.

Travel restores project files, so direct travel requests should be explicit and confirmed.
