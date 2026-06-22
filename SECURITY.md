# Security Policy

Torpor is a local recovery tool that reads, snapshots, verifies, and restores project files.

That makes security and restore safety critical.

## Supported Versions

Torpor is currently pre-release.

Security fixes should target `master` until public release branches exist.

## Reporting A Security Issue

Please do not publish exploit details before there is time to investigate and fix the issue.

For now, report privately through the maintainer's GitHub account:

- Maintainer: `Kylne700`

When GitHub private vulnerability reporting is enabled for this repository, this section should be updated with the preferred private reporting channel.

## What Counts As Security Sensitive

Examples include:

- restore path traversal
- symlink behavior that writes outside the workspace
- `.torpor/` being copied, deleted, restored, or overwritten as project state
- corrupted checkpoints passing verification
- malicious manifests causing file overwrite outside the project
- unsafe archive extraction
- unsafe restore staging behavior
- token, credential, or private data leakage through logs, transcripts, errors, reports, or reveal packages
- MCP tools allowing unsafe restore or travel without user intent
- command wrapper behavior that captures secrets unexpectedly

## Safety Rules

Torpor should:

- treat `.torpor/` as above time
- verify manifests, chunks, packs, graph metadata, and branch lineage before trusting history
- fail closed on corrupted or unsafe history
- avoid following unsafe restore paths
- rebuild restore targets in staging before replacing live files
- never restore `.torpor/` as project state
- keep public error messages useful without exposing secrets
- make dangerous MCP actions explicit

## Local Data Warning

Torpor is local-first.

It may store:

- file paths
- file contents
- diffs
- checkpoint metadata
- command/session evidence
- transcript data from wrapped CLI sessions

Do not publish `.torpor/` unless you understand what it contains.

Do not paste `.torpor/` contents into public issues if the project is private or sensitive.

## Current Scope

Torpor does not currently provide a hosted service.

The main security risks are:

- local file safety
- restore correctness
- dependency safety
- accidental exposure of private project data
- unsafe path handling
- unsafe MCP tool use

## Maintainer Response Goals

For serious security reports, the maintainer should aim to:

1. acknowledge the report
2. reproduce the issue
3. assess severity
4. prepare a fix
5. publish a security note or release when appropriate

Because Torpor is early, response times may vary.
