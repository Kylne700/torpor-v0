# Basic Time Travel

Use this example to test the smallest Torpor loop:

```bash
torpor setup --mode hybrid --profile safe
torpor on
printf 'safe\n' > app.txt
torpor save "safe checkpoint"
printf 'broken\n' > app.txt
torpor save "broken future"
torpor travel --branch main --checkpoint main-0001
cat app.txt
torpor verify
```

Expected result: `app.txt` returns to the saved checkpoint state, while `.torpor/` keeps the later history.
