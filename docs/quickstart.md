# Quickstart

This guide starts Torpor in a local project and saves a verified checkpoint.

## Install From This Checkout

```bash
cargo install --path . --locked
torpor --help
```

## Enable Torpor In A Project

Run this from the project root:

```bash
torpor setup --mode hybrid --profile safe
torpor on
torpor doctor
```

`hybrid` is the recommended starting mode: manual checkpoints are available, and agent integrations can save task-finished checkpoints when they are wired in.

## Save A Checkpoint

Create the first trusted baseline:

```bash
torpor zero create
torpor zero status
```

Then save normal checkpoints as work progresses:

```bash
torpor save "known-good checkpoint"
torpor checkpoints
torpor verify
```

Torpor defaults to priority `5`, which favors full recovery data.

## Work Through An Agent CLI

```bash
torpor run codex
```

or:

```bash
torpor run claude
```

Wrapped sessions are captured locally as recovery evidence.

## Travel Back

List what exists:

```bash
torpor branches
torpor checkpoints
```

Restore a checkpoint:

```bash
torpor travel --branch main --checkpoint main-0001
```

Torpor saves the current state as an escape checkpoint, restores the selected checkpoint, and continues on a new branch.

## Reveal Evidence

```bash
torpor reveal --level 2
```

Use a lower level for compact context and a higher level for more detailed evidence.

## Inspect Storage

```bash
torpor storage stats
torpor verify
```

Use Git and normal backups too. Torpor is a recovery layer for AI coding workflows, not a replacement for source control.
