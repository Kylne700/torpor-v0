# Contributing

Torpor is early, and the project is still shaping its public surface. Contributions are welcome when they protect the core idea: local, branch-aware recovery for AI coding sessions.

## What Helps Most

Good contributions usually do one of these:

- Improve checkpoint integrity.
- Make restore behavior safer.
- Make CLI workflows clearer.
- Improve tests around corruption, path safety, or branch lineage.
- Improve documentation without overclaiming what the tool can do today.

## Before Opening A Pull Request

Please run:

```bash
cargo test
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

If a change affects checkpointing, verification, restore, branch lineage, or `.torpor/` storage, include a regression test.

## Development Principles

- Keep `.torpor/` above time. Restore and snapshots must not copy, delete, or rewrite Torpor's own history store as project state.
- Fail closed. If history is corrupt or ambiguous, report the problem instead of accepting it silently.
- Keep branches explicit. Travel should create a continuation branch, not erase the failed future.
- Prefer small, reviewable changes.
- Match the existing Rust style and test structure.

## Reporting Bugs

Useful bug reports include:

- The command you ran.
- The expected behavior.
- The actual behavior.
- Relevant files under `.torpor/`, if safe to share.
- Whether `torpor verify` passes or fails.
- Your operating system and Rust version.

Please do not share private source code, credentials, or sensitive checkpoint data in public issues.

## Feature Ideas

Feature ideas are welcome, especially around:

- MCP tools.
- CLI adapter support.
- Transcript import and summarization.
- Recovery evidence summaries.
- Safer storage and verification.

For large features, open an issue first so the design can be discussed before implementation.
