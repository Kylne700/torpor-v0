# Threat Model

Torpor is a local recovery tool that reads, stores, verifies, and restores project files.

That creates security risks even without a hosted service.

## Assets

- project source code
- project secrets accidentally present in files
- `.torpor/` checkpoint contents
- transcripts from wrapped sessions
- branch lineage and checkpoint metadata
- restore targets

## Main Risks

- restore path traversal
- symlink behavior that writes outside the workspace
- `.torpor/` copied or restored as project state
- corrupted checkpoints passing verification
- malicious manifests causing unsafe writes
- unsafe archive extraction
- secrets appearing in logs, transcripts, reveal output, or issue reports
- unsafe MCP travel/restore triggered without user intent

## Design Rules

- `.torpor/` is above time.
- Restore paths must stay inside the project.
- History should be verified before restore.
- Unsafe or corrupt history should fail closed.
- Dangerous MCP actions should be explicit.
- Public error messages should avoid exposing secrets.

## User Responsibility

Do not publish `.torpor/` from private projects unless you understand what it contains.

Use Git and normal backups too.
