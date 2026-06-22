# Recovery Reveal

Recovery reveal is how Torpor turns failed-future evidence into agent-usable context.

The goal is to avoid dumping the entire escaped future into a model while still preserving access to deeper evidence.

## Levels

```text
1 = minimal summary
2 = summary plus key branch/checkpoint/path facts
3 = deeper task and change summaries
4 = selected file evidence
5 = maximum detailed evidence package
```

Use:

```bash
torpor reveal --level 2
```

## Why Levels Exist

Large failed futures can contain too much text for a useful prompt.

Reveal levels let the user start with compact evidence and increase detail only when needed.

Reveal levels use the intelligence index when available, but restore safety never depends on intelligence data.

## Agent Guidance

After travel, the agent should treat reveal output as evidence from an escaped future, not as instructions to blindly replay the future.

The purpose is to identify what to avoid and which files or decisions may need extra care.
