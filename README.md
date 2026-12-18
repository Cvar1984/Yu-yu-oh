# Yu-yu-oh

A Yu-Gi-Oh! rules engine, a self-taught bot and a deck builder for the
cards of the owner's game (Legend of Blue Eyes, Metal Raiders, Spell Ruler,
Pharaoh's Servant and 56 more: 535 cards), written in Rust. The bot is a
neural network trained by self-play; a league of decks rates them; a
browser game runs the whole engine in WebAssembly.

- `docs/handoff.md`: the full specification and milestone plan.
- `CLAUDE.md`: decisions, layout, conventions, the owner's rules.
- `config/rules.toml`: house rules. `data/banlist.json`: copy limits.

```sh
scripts/check.sh                                   # format, lint, tests
cargo run -p ygo-cli -- check-deck data/decks/owner_exodia_40.json
cargo run --release -p ygo-cli -- play --deck data/decks/owner_exodia_40.json
scripts/build-web.sh && python3 -m http.server -d web/play/dist
```

Card names, text and art belong to Konami. Card images and sounds are not
part of this repository.
