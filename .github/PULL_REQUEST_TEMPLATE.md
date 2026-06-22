## Summary

What does this change?

## Area

- [ ] CLI
- [ ] MCP
- [ ] checkpointing
- [ ] restore
- [ ] verification
- [ ] branch lineage
- [ ] docs
- [ ] tests
- [ ] other

## Safety

- [ ] This does not snapshot or restore `.torpor/` as project state.
- [ ] This fails closed on corrupt or unsafe history.
- [ ] This includes tests for restore/checkpoint/verification behavior if relevant.
- [ ] This does not expose secrets in logs or errors.

## Checks

- [ ] `cargo test`
- [ ] `cargo fmt --check`
- [ ] `cargo clippy --all-targets --all-features -- -D warnings`

## Notes
