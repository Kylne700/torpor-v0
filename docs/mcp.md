# MCP

Torpor exposes a stdio MCP server:

```bash
torpor mcp
```

Any compatible local MCP client can launch that command.

## Intended Tool Surface

The MCP server is designed around recovery operations:

- status
- save checkpoint
- task-finished checkpoint
- list branches
- list checkpoints
- reveal evidence
- analyze connected recovery evidence
- show file history for a project-relative path
- verify history
- travel

## Safety Model

Read-only or low-risk operations can be automatic.

Travel is different because it restores workspace files. Agent-facing command surfaces should ask for explicit confirmation before invoking travel with a concrete branch and checkpoint.

## Client-Neutral Design

The server is not Codex-specific or Claude-specific.

Codex, Claude Code, and future clients can point at the same `torpor mcp` command.
