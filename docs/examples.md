# Torpor Examples

## Example 1: Basic Safe Checkpoint

```bash
torpor on
torpor zero create
torpor save "project starts clean"
torpor verify
```

Use this before major AI coding work.

## Example 2: Running Codex Through Torpor

```bash
torpor on
torpor zero create
torpor run codex
```

After a meaningful task finishes:

```bash
torpor save "finished auth refactor"
torpor verify
```

## Example 3: Running Claude Through Torpor

```bash
torpor on
torpor zero create
torpor run claude
```

After meaningful changes:

```bash
torpor save "finished database cleanup"
```

## Example 4: Escaping A Broken Future

You saved a trusted checkpoint earlier:

```bash
torpor save "dashboard working"
```

Later, the project breaks.

Travel back:

```bash
torpor travel --branch main --checkpoint main-0001
```

Torpor will:

- save the current broken state as an escape checkpoint
- restore the trusted checkpoint
- create a continuation branch
- preserve the failed future as evidence

Then reveal useful evidence:

```bash
torpor reveal --level 2
```

## Example 5: Before A Risky Refactor

```bash
torpor save --priority 5 "before auth rewrite"
torpor run codex
```

If the rewrite fails:

```bash
torpor travel --branch main --checkpoint main-0001
```

## Example 6: Verify History Before Trusting It

```bash
torpor verify
```

Use this before major restores.

## Example 7: Portable Archive

Normal V2 checkpoints use verified compressed chunk packs.

Create a visible portable archive when you need one:

```bash
torpor pin-archive --branch main --checkpoint main-0001
torpor export --branch main --checkpoint main-0001 --archive main-0001.tar.zst
```

## Example 8: MCP Usage

Run Torpor as a stdio MCP server:

```bash
torpor mcp
```

Configure your MCP client to launch:

```text
torpor mcp
```

Agents can use MCP tools for status, save checkpoint, list branches, list checkpoints, reveal evidence, verify, and travel.

```bash
torpor analyze
torpor file-history src/app.py
```
