# Zero Baseline

Zero is the first trusted origin reality for a Torpor project.

It gives the user a simple mental model:

```text
zero = origin reality
checkpoint = complete logical project state
object store = unique bytes
manifest = recipe to reconstruct reality
```

## Create Zero

```bash
torpor zero create
```

This creates a normal verified priority-5 checkpoint and then writes zero metadata under:

```text
.torpor/zero/
  manifest.json
  merkle.json
  summary.md
```

Zero does not duplicate the whole project into a new folder by default.

The exact project bytes are stored through Torpor's existing checkpoint manifest, content-addressed chunks, compressed packs, and chunk locator indexes.

## Check Zero

```bash
torpor zero status
torpor verify
```

`torpor verify` checks that zero metadata still points to an existing verified checkpoint and that the zero Merkle data matches the source checkpoint's file state.

## Why Zero Is Metadata

Zero is not a second source of truth.

`.torpor/` remains the source of truth, and the source checkpoint remains the reconstructable state. Zero is a named baseline over that verified checkpoint's file-state recipe.

This avoids a dangerous split where `.torpor/zero` and normal checkpoint file contents could disagree, while still allowing storage metadata such as pinned archive references to be added later.

## Portable Archives

Zero does not create `workspace.tar.zst` by default.

If you need a portable archive for the source checkpoint, use:

```bash
torpor pin-archive --branch main --checkpoint main-0001
torpor export --branch main --checkpoint main-0001 --archive zero-main-0001.tar.zst
```
