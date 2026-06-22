# Torpor Architecture

## Overview

Torpor is a local, branch-aware recovery system for AI coding sessions.

It stores project recovery history under `.torpor/`, which is treated as above time.

## Main Components

```text
Torpor CLI
  -> activation
  -> checkpoint save/list
  -> travel
  -> reveal
  -> verify
  -> wrappers

Torpor Core
  -> event graph
  -> branch lineage
  -> checkpoint engine
  -> restore engine
  -> verification engine

Storage Layer
  -> zero baseline metadata
  -> manifests
  -> content-addressed chunks
  -> compressed packs
  -> Merkle roots
  -> optional portable archives

MCP Server
  -> status
  -> save
  -> list checkpoints
  -> list branches
  -> reveal
  -> verify
  -> travel

CLI Adapters
  -> Codex
  -> Claude
  -> future agents
```

## Above-Time Rule

`.torpor/` must never be included in snapshots or restores.

Project files can move through time. Torpor history does not.

## Branch Model

Every travel operation preserves the branch being escaped and creates a continuation branch from the restored checkpoint.

The failed future is kept as evidence instead of being overwritten.

## Checkpoint Model

Zero is the first trusted baseline. It is stored as metadata over a normal verified checkpoint, not as a separate restore truth.

Checkpoint priorities:

```text
1 = compact task log only
2 = task log plus changed/created/deleted path list
3 = task log plus compact diffs
4 = task log plus full changed/created/deleted file content
5 = full workspace recovery data, excluding .torpor/
```

Current V2 storage uses verified compressed chunk packs as the normal recovery store. Portable `workspace.tar.zst` archives are created explicitly with `torpor pin-archive` or `torpor export`.

## Verification Model

A checkpoint is not trusted until it is verified.

Torpor verifies:

- manifests
- content hashes
- pack hashes
- chunk data
- optional workspace archives
- Merkle roots
- branch lineage
- restore paths
- `.torpor/` exclusion rules

## Restore Model

Restore should:

1. verify the target checkpoint
2. save an escape checkpoint for the current state
3. restore the selected checkpoint
4. create a continuation branch
5. never restore `.torpor/` as project state
6. record the result

## MCP Safety

Dangerous operations like travel/restore must be explicit.

Agents should not silently rewrite project state. Torpor's MCP skill asks for confirmation before direct travel calls with a chosen branch and checkpoint.

## Future Architecture

Future work may include:

- better semantic summaries
- Obsidian export
- risk analytics
- additional CLI adapters
- stronger storage compaction
- richer timeline visualization
