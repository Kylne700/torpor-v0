# Torpor Vision

AI coding agents make software development faster.

But speed creates a new failure mode:

> The project does not break all at once. It drifts into a broken future.

A human developer may notice too late that the structure is tangled, fixes contradict each other, and the agent no longer understands the original direction.

Git can restore files.

Torpor is about restoring recoverability.

## Core Belief

Failed futures should not be erased.

They should be preserved as evidence.

When a project reaches a bad state, the user should be able to:

1. preserve the broken future
2. return to a trusted checkpoint
3. continue on a new branch
4. reveal only the evidence needed to avoid repeating the same failure

## Above Time

`.torpor/` is above time.

It is not part of the project state that gets restored.

It is the observer layer that remembers every timeline.

## Human-AI Development Needs Recovery

Torpor exists because AI-assisted coding is different from ordinary coding.

Agents can touch many files quickly. They can fix visible bugs while creating hidden long-term damage. They can forget old assumptions. They can produce confident but wrong repairs.

Torpor gives that workflow a local safety layer.

## Long-Term Goal

Torpor should become recovery infrastructure for AI coding sessions:

- branch-aware history
- verified checkpoints
- failed-future evidence
- controlled reveal
- MCP integration
- local-first storage
- analytics over project drift
- optional human-readable knowledge graphs

The goal is not to replace Git.

The goal is to make AI-assisted development more survivable.
