# Broken Future Recovery

This example models the main Torpor story:

1. save a trusted checkpoint
2. let the project drift into a bad state
3. travel back
4. continue on a new branch
5. reveal failed-future evidence

```bash
torpor setup --mode hybrid --profile safe
torpor on
torpor save "trusted baseline"

# make risky changes here

torpor save "bad future"
torpor travel --branch main --checkpoint main-0001
torpor reveal --level 2
```
