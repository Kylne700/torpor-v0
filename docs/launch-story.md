# Why Torpor Exists

Torpor came from a real problem in long AI-assisted projects.

The project works. The agent helps. Each individual change looks reasonable.

Then, after enough sessions, the project reaches a state where the visible bug is not the whole problem. The real issue is spread across earlier refactors, fixes, deletions, renames, and assumptions that no longer fit together.

At that point, "please fix it" can make things worse because the agent is trying to repair a future that already drifted.

Torpor's answer is simple:

- save trusted checkpoints
- preserve broken futures as evidence
- travel back to safety
- continue on a new branch
- reveal only the evidence needed for the next attempt

Git remains source control.

Torpor is recovery for AI coding workflows.
