# Contributing

Torpor is early, and the project is still shaping its public surface.

Contributions are welcome when they protect the core idea:

> local, branch-aware recovery for AI coding sessions.

## What Helps Most

Good contributions usually improve one of these:

- checkpoint integrity
- restore safety
- path safety
- branch lineage correctness
- MCP tool safety
- CLI clarity
- test coverage
- documentation accuracy
- examples
- install experience

## Before Opening A Pull Request

Please run:

```bash
cargo test
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

If a change affects checkpointing, verification, restore, branch lineage, MCP tools, or `.torpor/` storage, include a regression test.

## Development Principles

- Keep `.torpor/` above time.
- Restore and snapshots must not copy, delete, or rewrite Torpor's own history store as project state.
- Fail closed when history is corrupt, ambiguous, or unsafe.
- Keep branches explicit.
- Travel should create a continuation branch instead of erasing the failed future.
- Prefer small, reviewable changes.
- Do not overclaim unfinished behavior.
- Match the existing Rust style and test structure.
- Make dangerous behavior explicit.

## Reporting Bugs

Useful bug reports include:

- the command you ran
- expected behavior
- actual behavior
- whether `torpor verify` passes or fails
- operating system
- Rust version
- Torpor version or commit
- minimal reproduction if possible

Please do not share private source code, credentials, secrets, or sensitive checkpoint data in public issues.

## Feature Ideas

Feature ideas are welcome, especially around:

- MCP tools
- CLI adapter support
- transcript summarization
- recovery reveal
- restore verification
- examples
- UX improvements

## Pull Request Style

Good PRs are:

- focused
- tested
- documented
- honest about limitations
- careful with restore safety

Large rewrites should start as an issue or discussion first.
