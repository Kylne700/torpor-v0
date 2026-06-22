# Travel Model

Travel is the core recovery action.

It restores a trusted checkpoint while preserving the state being escaped.

## Why Travel Creates A New Branch

If you travel from day 10 back to day 8, the next work should not overwrite the original day 9 and day 10 history.

Torpor creates a continuation branch so the new work is clearly marked as a new timeline that started from an earlier checkpoint.

## Travel Flow

```text
1. User selects a source branch and checkpoint.
2. Torpor verifies the target checkpoint.
3. Torpor saves the current workspace as an escape checkpoint.
4. Torpor restores the selected checkpoint.
5. Torpor creates a continuation branch.
6. Torpor records the travel event.
7. The escaped future remains available as evidence.
```

## Explicit Selection

Travel can be launched interactively:

```bash
torpor travel
```

or with an explicit target:

```bash
torpor travel --branch main --checkpoint main-0001
```

## Safety Rule

Travel changes project files.

Agent-facing flows should make this explicit and avoid hidden restore operations.
