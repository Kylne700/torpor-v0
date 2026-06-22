# Storage And Integrity

Torpor stores local recovery history under `.torpor/`.

`.torpor/` is above time: it is never restored as project state.

## Current Storage Model

Current V2 storage uses:

- a checkpoint-backed zero baseline
- checkpoint manifests
- content-addressed chunks
- compressed chunk packs
- chunk locator indexes
- content hashes
- pack hashes
- Merkle roots
- branch lineage metadata
- optional portable workspace archives
- always-on intelligence observations under `.torpor/intelligence/`

Normal priority `5` checkpoints use verified compressed chunk packs as the recovery store.

The zero baseline is metadata over a normal verified checkpoint's file state. It does not create a separate restore truth and does not pin a portable archive unless the user explicitly asks for one.

Portable `workspace.tar.zst` archives are created explicitly:

```bash
torpor pin-archive --branch main --checkpoint main-0001
torpor export --branch main --checkpoint main-0001 --archive main-0001.tar.zst
```

## Archive Inspection

Pinned archives are stored under:

```text
.torpor/timelines/<branch>/backups/<checkpoint>/workspace.tar.zst
```

They use zstd level `22` with long-distance matching. External inspection may require:

```bash
zstd --long=31 -d -c .torpor/timelines/<branch>/backups/<checkpoint>/workspace.tar.zst | tar -tf -
```

## Verification

Use:

```bash
torpor verify
```

Torpor checks graph metadata, branch lineage, manifests, chunks, packs, optional archives, restore-critical paths, and `.torpor/` exclusion rules.

## Failure Policy

Torpor should fail closed.

If history is corrupt, ambiguous, or unsafe, Torpor should refuse to trust it instead of silently restoring unsafe state.
