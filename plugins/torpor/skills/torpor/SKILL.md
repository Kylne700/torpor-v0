---
name: torpor
description: Use when the user invokes $torpor in Codex, /torpor:torpor in Claude Code, or asks to control Torpor checkpoints, timeline branches, travel, reveal, verify, activation, or task-finished saves from inside an AI coding CLI.
---

# Torpor

Use Torpor MCP tools first. Fall back to the `torpor` CLI only when the needed MCP tool is unavailable.

## Command Map

Use `$torpor` in Codex and `/torpor:torpor` in Claude Code. Treat the commands below as the same Torpor intent in either CLI.

- `$torpor help`: Show the available commands below.
- `$torpor setup`: If the user did not specify a mode, ask them to choose `hybrid` (recommended), `automatic`, or `manual`. Then run `torpor setup --mode <mode> --profile safe`.
- `$torpor status`: Call `torpor_status`.
- `$torpor on`: Run `torpor on`.
- `$torpor off`: Run `torpor off`.
- `$torpor zero create`: Run `torpor zero create` to create the first trusted zero baseline.
- `$torpor zero status`: Run `torpor zero status`.
- `$torpor save [message]`: Call `torpor_save_checkpoint` without priority unless the user explicitly asks for a lower priority. Torpor defaults to priority `5`.
- `$torpor done [message]`: Call `torpor_task_finished`; let Torpor use its default priority unless the user explicitly asks for another priority.
- `$torpor checkpoints`: Call `torpor_list_checkpoints`.
- `$torpor branches`: Call `torpor_list_branches`.
- `$torpor verify`: Call `torpor_verify`.
- `$torpor reveal [1-5]`: Call `torpor_reveal`; omit the level unless the user explicitly asks for a compact evidence view. Torpor defaults to level `5`.
- `$torpor travel`: Use the CLI picker with `torpor travel` when the user wants to choose interactively.
- `$torpor travel <branch> <checkpoint>`: Explain that travel restores workspace files and ask for explicit confirmation before calling `torpor_travel` with `confirm=true`.

## Task Finish Behavior

When a normal user task is fully complete in an activated Torpor project, call `torpor_task_finished` with a short factual message. Do not call it while work is still in progress.

If Torpor is inactive, do not fail the task. Say Torpor is inactive and suggest the matching `on` command for the current CLI.
