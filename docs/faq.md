# FAQ

## Is Torpor A Replacement For Git?

No.

Git is source control.

Torpor is a recovery layer for AI coding sessions.

Use both.

## Why Not Just Use Git Branches?

Git branches track source history.

Torpor also tracks AI-session recovery evidence, checkpoint priorities, failed futures, reveal levels, and branch-aware travel semantics designed around agent workflows.

## What Does "Above Time" Mean?

`.torpor/` stores Torpor's permanent history.

When project files travel back to an older checkpoint, `.torpor/` does not travel back.

It remembers all timelines.

## What Is Zero?

Zero is the first trusted baseline for a Torpor project.

`torpor zero create` creates a normal verified checkpoint, then writes `.torpor/zero/` metadata that names that checkpoint as the origin reality.

Zero does not become a second restore engine.

## Does Torpor Upload My Code?

No.

Torpor is local-first.

Your data stays on your machine unless you choose to share it.

## Can `.torpor/` Contain Sensitive Data?

Yes.

It may contain file contents, paths, checkpoint metadata, diffs, and transcripts from wrapped sessions.

Do not publish `.torpor/` unless you understand what it contains.

## Can Torpor Prevent All AI Mistakes?

No.

Torpor does not make agents perfect.

It makes bad futures more recoverable.

## Does Torpor Guarantee Restore Success?

Torpor verifies checkpoints and tries to fail closed.

But no tool can make faulty disks, operating system issues, or every possible edge case impossible.

Use Git and normal backups too.

## Why Preserve Broken Futures?

Because broken futures contain evidence.

They can show which decisions caused drift, which files became risky, and what the agent should avoid repeating after travel.

## Why Reveal Levels?

Dumping an entire failed future into an AI context wastes tokens and can confuse the model.

Reveal levels expose only the evidence needed for the current recovery task.

## What is Torpor intelligence?

It is an always-on compact evidence layer under `.torpor/intelligence/`.
It records small observations and rebuildable indexes so humans and agents can understand how checkpoints, files, branches, and failed futures connect.

## Why Is This Useful For Vibe Coding?

AI coding sessions move quickly and can touch many files.

Torpor gives that workflow a recovery system designed for time, branches, and failed futures.
