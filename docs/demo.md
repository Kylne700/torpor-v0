# Torpor 60-Second Demo

This demo shows the core recovery loop on a small project before you trust Torpor with a larger one.

## Goal

You will:

1. Set up Torpor.
2. Save a known-good checkpoint.
3. Break a file on purpose.
4. Save the broken future.
5. Travel back to the known-good checkpoint.
6. Verify that Torpor still trusts the stored history.

## Run It

Create a temporary project:

```bash
mkdir torpor-demo
cd torpor-demo
printf 'print("safe version")\n' > app.py
```

Start Torpor and save the safe state:

```bash
torpor setup --mode hybrid
torpor doctor
torpor save "safe checkpoint"
```

Break the project on purpose and preserve that broken future:

```bash
printf 'raise RuntimeError("broken future")\n' > app.py
torpor save "broken future"
torpor checkpoints
```

Travel back to the safe checkpoint:

```bash
torpor travel --branch main --checkpoint main-0001
cat app.py
torpor verify
```

Expected result:

```text
print("safe version")
verification passed: 3 checkpoint(s)
```

The exact checkpoint count and branch name can differ as Torpor evolves. The important behavior is that the broken state is preserved in `.torpor/`, the safe checkpoint is restored, and verification still passes.

## What This Proves

This demo is small, but it exercises the core idea:

- Torpor keeps `.torpor/` outside normal project restores.
- A failed future can be preserved instead of deleted.
- A trusted checkpoint can be restored.
- Stored history is checked before Torpor reports success.

For real AI coding sessions, the same flow protects long-running work where the bad change may be spread across several prompts, files, and sessions.
