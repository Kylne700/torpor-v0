# Torpor

Torpor is a local, branch-aware time-travel system for AI coding sessions.

It started from a real failure mode in long AI-assisted projects: the project can move fast for days, then become hard to repair because the bad decisions are spread across time. Torpor keeps verified checkpoints and branch history under `.torpor/` so a broken future can be preserved while work continues from an earlier trusted state.

The goal is not to replace Git. Git is still the source-control layer. Torpor is a recovery layer for AI coding workflows: checkpoints, failed-future evidence, branch-aware restore, and integrity checks designed around the way agent sessions actually drift.

Torpor's trust model is conservative. It writes verified state, hashes what it stores, checks archives and packs before relying on them, and fails closed when integrity evidence does not match.

## Why Torpor Exists

Imagine you are building a long-term project with AI coding CLIs such as Codex, Claude Code, OpenCode, or other local agents. At first, everything feels fast. You ask the agent to add a feature, fix a bug, rename files, improve the structure, update tests, and clean up old code. Each task looks reasonable when it happens.

After many sessions, the project starts acting wrong. The bug is not in one obvious file. It may come from a refactor done three days ago, a helper function changed yesterday, a deleted config file, and a "quick fix" that made sense at the time. Now the agent is trying to repair a system that already has several layers of past decisions built into it.

Git helps when you made clean commits at the right moments. But AI work often moves through messy middle states: prompts, tool calls, partial edits, failed fixes, deleted files, and changes that looked fine until later. When the project breaks, asking the agent to "undo the bad parts" can be risky because the agent may not know exactly where the damage started.

Torpor is built for that situation. It keeps local checkpoints and branch history for AI coding sessions, so you can preserve the broken state, go back to a trusted checkpoint, and continue from there without deleting the evidence of what went wrong.

## What Torpor Does

Torpor gives an AI coding project its own local recovery history:

- Save verified checkpoints while you work.
- Keep `.torpor/` outside normal project restores, so history survives time travel.
- Preserve the broken state before traveling back.
- Restore a trusted checkpoint and continue on a new branch.
- Verify stored manifests, chunks, packs, archives, and branch metadata before trusting them.

Use Torpor when:

- An AI agent is making real edits across more than one sitting.
- The project is large enough that "just ask the agent to undo it" is risky.
- You want to preserve a broken future before returning to a trusted checkpoint.
- You need branch-aware recovery without deleting the evidence of what failed.
- You want local, inspectable checkpoints with hashes, manifests, verification, and restore checks.

You probably do not need Torpor for a throwaway one-file experiment. For serious AI-assisted projects, it belongs next to Git because it protects a different layer of work.

## Current Status

Implemented pieces include:

- Project activation with `torpor on`, `torpor off`, `torpor status`, and `torpor doctor`.
- Branch-first `.torpor/` storage with a default `main` timeline.
- Verified checkpoints with priority `1-5`, defaulting to priority `5`, with content-addressed chunks, compressed packs, optional maximum-compression workspace archives, manifests, hashes, and Merkle roots.
- Branch and checkpoint listing.
- Integrity verification with `torpor verify`.
- Recovery reveal output with level `5` as the default evidence view.
- CLI wrapper support through `torpor run codex` and `torpor run claude`.
- PTY transcript capture for wrapped CLI sessions under `.torpor/timelines/<branch>/sessions/`.
- User-facing `torpor travel` support with either `--branch <id> --checkpoint <id>` or an interactive branch/checkpoint picker. Travel saves an escape checkpoint, restores the target checkpoint, and creates a continuation branch.
- Real stdio MCP server mode with tools for status, checkpoint save/list, branch list, verify, reveal, and travel.

## How It Works

Torpor stores its own state in `.torpor/`. That directory is treated as above time: project snapshots and restores never include it.

A typical flow is:

1. Enable Torpor in a project.
2. Save a trusted checkpoint.
3. Keep working, even if the project later becomes broken.
4. Save or preserve the broken state as evidence.
5. Travel back to the trusted checkpoint.
6. Continue on a new branch while the failed future remains available for inspection.

## Storage And Archives

Every checkpoint is backed by a manifest, content hashes, chunk data, and verification logic. Default priority `5` checkpoints use compressed pack files as the normal restore path. V2 checkpoints do not duplicate every save into a full-project archive; use `torpor pin-archive` or `torpor export` when you want a portable `workspace.tar.zst`. That archive is written as a deterministic tar stream with zstd level `22`, zstd frame checksum enabled, and long-distance matching enabled. `torpor verify` checks the graph metadata, branch lineage, manifests, chunks, packs, pinned workspace archives, and restore-critical path rules before reporting success.

Because pinned and exported Torpor archives use an extreme zstd long-distance window, external inspection tools may need the matching long-window flag:

```bash
zstd --long=31 -d -c .torpor/timelines/<branch>/backups/<checkpoint>/workspace.tar.zst | tar -tf -
```

## First Safe Demo

Use this path to see the recovery loop before trusting Torpor with a large project:

```bash
torpor setup --mode hybrid
torpor doctor
torpor save "safe checkpoint"
# edit or intentionally break a small file
torpor save "broken future"
torpor checkpoints
torpor travel --branch main --checkpoint main-0001
torpor verify
```

After travel, Torpor keeps the failed future in `.torpor/` and continues from the restored checkpoint on a continuation branch.

For a copy-paste walkthrough with expected output, see [docs/demo.md](docs/demo.md).

## Basic Commands

```bash
torpor setup
torpor doctor
torpor on
torpor status
torpor run codex
torpor run claude
torpor save "safe checkpoint"
# Advanced lighter checkpoint: torpor save --priority 3 "path-level evidence"
torpor branches
torpor checkpoints
torpor pin-archive --branch main --checkpoint main-0001
torpor export --branch main --checkpoint main-0001 --archive portable-main-0001.tar.zst
torpor travel
torpor travel --branch main --checkpoint main-0001
torpor reveal
# Advanced compact evidence: torpor reveal --level 2
torpor verify
torpor off
```

## Codex Setup

Build Torpor and register the stdio MCP server with Codex:

```bash
cargo install --path . --locked
codex mcp add torpor -- torpor mcp
codex mcp list
```

For the Codex `$torpor` command surface, install the bundled skill:

```bash
mkdir -p ~/.codex/skills
cp -R plugins/torpor/skills/torpor ~/.codex/skills/torpor
```

Then use Torpor from inside Codex:

```text
$torpor setup
$torpor status
$torpor done implemented the requested change
$torpor checkpoints
$torpor verify
```

`torpor setup` keeps first-time configuration simple:

- `manual`: checkpoint only when you ask.
- `automatic`: checkpoint after every completed agent task.
- `hybrid`: recommended default; routine task-finish checkpoints plus manual saves for important moments.

The MCP server is client-neutral. Any compatible local agent client can launch the same `torpor mcp` command when its MCP configuration points at this binary.

Wrapped sessions launched with `torpor run codex` or `torpor run claude` are run through a PTY and recorded as JSON Lines transcripts in the active branch's `sessions/` directory. This does not replace a CLI's built-in resume or session history, but it gives Torpor its own local evidence trail for what happened during wrapped sessions.

## Claude Code Setup

Build Torpor and validate the bundled Claude Code plugin:

```bash
cargo install --path . --locked
claude plugin validate plugins/torpor
```

Load the plugin while developing from this checkout:

```bash
claude --plugin-dir plugins/torpor
```

The Claude plugin reuses the same `.mcp.json` server definition and Torpor skill as the Codex plugin. It also bundles Claude hooks that notice ordinary `Write`, `Edit`, `NotebookEdit`, and `Bash` tool activity in active automatic or hybrid Torpor projects. The Stop hook does not checkpoint blindly; it asks Claude to call Torpor's task-finished tool when the current user task is actually complete and changed workspace state is not already checkpointed.

Use the namespaced skill from inside Claude Code:

```text
/torpor:torpor setup
/torpor:torpor status
/torpor:torpor done implemented the requested change
/torpor:torpor checkpoints
/torpor:torpor verify
```

For MCP-only Claude Code use without the bundled skill, register the same stdio server directly:

```bash
claude mcp add torpor -- torpor mcp
```

`.torpor/` is above time: Torpor never snapshots, restores, rewinds, deletes, or overwrites `.torpor/` as project state. It is the permanent history store that survives checkpoint and restore operations.

## Project Values

- Local first: project history stays on the user's machine unless they choose to push it.
- Fail closed: corrupted manifests, chunks, packs, graph metadata, or branch lineage should stop recovery instead of being accepted silently.
- Inspectable recovery: `torpor doctor`, `torpor verify`, and the branch/checkpoint commands should make the recovery state understandable before a user travels.
- Branch aware: traveling back creates a continuation branch instead of pretending the failed future never happened.
- Honest scope: early features are marked clearly, and unfinished surfaces are not presented as complete.

## Development Checks

```bash
cargo test
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

## Trust And Credits

Created by Kylne700. Torpor is designed to support AI coding workflows across local agent CLIs, but this project does not claim official affiliation with OpenAI, Anthropic, or any other vendor.

See [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md), [CONTRIBUTING.md](CONTRIBUTING.md), and [SECURITY.md](SECURITY.md).
