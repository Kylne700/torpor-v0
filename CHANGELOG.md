# Changelog

All notable changes to Torpor will be documented here.

Torpor is currently pre-release. Until public release tags are established, this changelog tracks project-facing changes at a high level.

## Unreleased

- Added checkpoint-backed zero baseline support with `torpor zero create` and `torpor zero status`.
- Added public documentation for quickstart, examples, Codex, Claude Code, MCP, storage integrity, travel, reveal, FAQ, and threat model.
- Added repository contribution, security, acknowledgement, roadmap, architecture, vision, and code of conduct documents.
- Added GitHub issue templates, pull request template, Dependabot configuration, CODEOWNERS, and CI workflow polish.
- Clarified the current V2 storage model: verified compressed chunk packs are the normal recovery store, while portable archives are explicit through `pin-archive` and `export`.
