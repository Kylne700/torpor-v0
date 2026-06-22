# Changelog

All notable changes to Torpor will be documented here.

Torpor is currently pre-release. Until public release tags are established, this changelog tracks project-facing changes at a high level.

## Unreleased

- Added always-on intelligence storage under `.torpor/intelligence/` with compact observations, rebuildable `index.json`, and human-readable `latest.md`.
- Added checkpoint, file-change, travel, archive, and reveal observations so Torpor can connect recovery evidence across branches and failed futures without storing full source files or giant diffs.
- Added `torpor analyze` and `torpor file-history <path>` for compact human-readable timeline analysis.
- Added MCP tools for intelligence analysis and file history.
- Hardened `torpor verify` to validate intelligence observations, anchors, safe paths, rebuilt index consistency, and stale `latest.md` reports without rewriting derived files.
- Updated README and docs for intelligence, reveal, MCP, storage integrity, examples, and FAQ.
- Added checkpoint-backed zero baseline support with `torpor zero create` and `torpor zero status`.
- Added public documentation for quickstart, examples, Codex, Claude Code, MCP, storage integrity, travel, reveal, FAQ, and threat model.
- Added repository contribution, security, acknowledgement, roadmap, architecture, vision, and code of conduct documents.
- Added GitHub issue templates, pull request template, Dependabot configuration, CODEOWNERS, and CI workflow polish.
- Clarified the current V2 storage model: verified compressed chunk packs are the normal recovery store, while portable archives are explicit through `pin-archive` and `export`.
