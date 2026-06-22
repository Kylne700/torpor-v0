# Security Policy

Torpor is a local recovery tool that reads, snapshots, verifies, and restores project files. That makes safety important even while the project is early.

## Supported Versions

Torpor is currently pre-release. Security fixes should target `master` until public release branches exist.

## Reporting A Security Issue

If you find a security issue, please do not publish exploit details before there is time to investigate and fix it.

For now, report privately through the maintainer's GitHub account:

- GitHub: `Kylne700`

When public security advisories are enabled for the repository, this policy should be updated with the preferred private reporting channel.

## What Counts As Security Sensitive

Examples:

- Restore path traversal.
- Symlink behavior that writes outside the workspace.
- A corrupted checkpoint passing verification.
- `.torpor/` being copied, deleted, or restored as project state.
- A malicious manifest causing file overwrite outside the project.
- Token, credential, or private data leakage through logs or reports.

## Project Safety Rules

Torpor should:

- Treat `.torpor/` as above time.
- Verify manifests, chunks, packs, graph metadata, and branch lineage before trusting history.
- Fail closed on corrupted or unsafe history.
- Avoid following unsafe restore paths.
- Keep public error messages useful without exposing secrets.

## Current Scope

Torpor is local-first and does not currently provide a hosted service. The main security risks are local file safety, restore correctness, dependency safety, and accidental exposure of private project data.
