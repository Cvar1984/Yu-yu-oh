# Yu-yu-oh: Rust Yu-Gi-Oh! engine, bot and deck builder (LOB / MRD / SRL / PSV + EXTRA)

Full spec: `docs/handoff.md` (its dated updates win over older sections). Each milestone's plan and gate report: `docs/m*-plan.md`. This file holds what every session must know.

## Decisions already made (change only with the owner)

- Rust for everything: engine, AI, deck builder, CLI. One Cargo workspace, edition 2024.
- Card pool: the 536 cards of the owner's game: the 479 of LOB, MRD, SRL and PSV (Pharaoh's Servant) plus 57 EXTRA cards the game lists outside those sets, shipped as JSON. Card id (the official password) is the key in every file. The owner's in-game list, read page by page on 2026-12-18, is `docs/game-card-index.txt`; it added Lord of D. and is the source of the ban list.
- Full official chain rules. House rules live in `config/rules.toml`; copy limits in `data/banlist.json`. Nothing about limits or rules is hard-coded; a rule change must never need a recompile.
- `ygo-engine` knows nothing about AI or UI, does no I/O, and takes randomness only from a seed, so it also builds to WebAssembly.
- Card images are Konami-owned and never committed (`images/` is git-ignored); so are sounds (`audio/`).
- Effects never go into `cards.json`; they are Rust scripts in `ygo-cards`, keyed by card id.
- The trained network is the bot (owner, 2026-11-25); the random bot stays as the floor and the fuzzing driver.
- Decks use the whole card pool under the ban list (owner, 2026-11-28: the save games, their decks and collections were removed). `data/decks/` holds the owner's in-game save slots (2026-12-18, read from screenshots): slot 1, their Exodia deck (`owner_exodia_40.json`, replacing the 2026-12-03 version), and slot 3 (`owner_slot3_40.json`, style "Slot 3" with no rule). The six enemy decks, the five themed owner decks and the built Toon deck broke the game's limits and were removed (owner, 2026-12-18), and so were their styles. Tests that need more decks use `ygo_engine::testing::pool_deck(part)` (40 different Main Deck cards in id order, legal, no file), never copies of removed decks.

## Layout

| Path | Job | May depend on |
| --- | --- | --- |
| `crates/ygo-data` | Load and validate cards, ban list, collection, decks, rules | serde, serde_json, toml |
| `crates/ygo-engine` | Game state, rules, chains, effect API, legal actions, replays | ygo-data |
| `crates/ygo-cards` | One effect script per non-Normal card | ygo-engine |
| `crates/ygo-ai` | Bots: the network (`neural`) and the network-guided search (`mcts`), both behind feature `neural`, the random bot; what the network reads (`encode`) | ygo-engine, burn (optional) |
| `crates/ygo-train` | Training (`imitation`, `selfplay`), the league (`league`, `glicko`) | ygo-ai (neural), ygo-deckbuilder, burn |
| `crates/ygo-deckbuilder` | Deck search (M8, `docs/m8-design.md`, ADR-0002): `Arena` (games between two decks, one `Outcome` per seed), slot-keeping, style-keeping `mutate` (`data/styles.json`), the `race`, the sequential `test` (Pocock), exact opening-hand `odds`, the resumable run (`build`: lanes per style, round-robin, state saved after each round); no burn | ygo-data, ygo-engine |
| `crates/ygo-play` | A human against a bot without a screen: `PlaySession`, card text (`describe`), bots by name, deck checks | ygo-ai, ygo-cards |
| `crates/ygo-wasm` | The game for a web page: JSON commands in, JSON views out; WebAssembly exports for `wasm32` only | ygo-play |
| `crates/ygo-cli` | The `ygo` binary | all of the above |
| `web/play/` | The browser game: the engine in WebAssembly, built by `scripts/build-web.sh` into `web/play/dist/` (git-ignored) | ygo-wasm |
| `config/rules.toml` | House rules; also names the card, ban list and Token files | |
| `data/` | Cards, ban list, Tokens, decks, styles (`styles.json`), built decks (`built/`), held-out decks (`bench/`), the shipped networks (`data/networks/best.bpk`, alone; `search.bpk`, the search bot's); see `data/README.md` | |
| `tools/` | `refresh_cards.py` (cards and images), `deck_trim.py` and `deck_theme.py` (network-judged deck building), `ladder.py` (bot ladder), `ship_check.py` (the shipping rule for a new network), `web_*_check.js` (browser checks, Node and Playwright) | |
| git-ignored | `images/`, `audio/`, `records/` (game records), `build/` (deck builder runs), `checkpoints/` (networks; `owner-2.bpk`, `train/best.bpk`, `wide-shipped.bpk` and `v2-shipped.bpk` are the earlier shipped networks, oldest first), `league/` (league files) | |

## Status

Milestones and gates: `docs/handoff.md`. Do not start a milestone before the previous gate passes.

- M0 to M5 passed (data, engine, chains, all 535 cards then in the pool scripted with rulings tests; Lord of D., the 536th, 2026-12-18, records and play, search). The rules and every script follow the modern official rules and text (`docs/card-audit.md`); the 71 Traps were checked again against the TCG rules (`docs/trap-audit.md`, `tests/trap_timing.rs`). The prototype's 77 acceptance cases are Rust tests (`docs/acceptance.md`).
- M6 passed (2026-11-28, `docs/m6-plan.md`): the network (burn, wide widths) learned by imitation, then AlphaZero self-play (`ygo train`, a candidate promoted only past a 2,000-game gate). On fresh seeds each shipped network beats the one before it (66.65% ±2.07, then 52.18% ±1.55); the shipped one beats random 99.1%, and its search beats it alone 58.25% ±4.83.
- M7 passed (2026-11-28, `docs/m7-plan.md`): the league ran 50 generations unattended (23.5 minutes, 80,280 games); its best decks, all descended from the E5 DARK Plasma deck, score 72.7% ±5.4 against the fixed decks.
- Since 2026-11-29 the league keeps every style evolving (`lineage_quota`, below).
- Network v2 shipped (2026-12-05, `docs/network-v2-plan.md`, `docs/adr/0001-network-card-identity.md`): the network also learns a vector per card (`Widths::CARDS`); trained from the shipped weights by self-play over all 144 deck pairings, it beats the network before it alone 54.95% ±1.29 (5,750 games, 54.13% ±1.86 in the non-Exodia mirrors) and with search 52.67% ±4.00.
- Generalization (2026-12-18, `docs/generalization-plan.md`, CPU only): train the network on random legal decks and mutants of the save slots (`ygo gen-decks`) until it stops improving, judged on held-out decks (`data/bench/`), then build decks with it. Self-play stalled until the value head was calibrated on the new decks (it misjudged them, which misled the search). Shipped 2026-12-19: calibrated, then trained on the owner's two decks; against the network before it, alone, 57.40% ±1.94 (2,500 games; slot 3 mirror 54.50% ±3.09, Exodia mirror 58.90%), with search 46.00% ±6.91 (200 games). The earlier network is `checkpoints/v2-shipped.bpk` (git-ignored). Further self-play made networks better guides for the search but worse alone, so the search bot got its own network (owner, 2026-12-21): `data/networks/search.bpk`, from 400-step self-play on the owner's decks, beats the one before it with search on both sides 63.47% ±3.45 (750 games; slot 3 mirror 61.20% ±6.04, Exodia mirror 73.2%).
- Next: M8, the deck builder; its gate is judged in a league (see "Still open").

## Conventions

- Keep it simple: no abstraction before the second use, no dependency before it is needed. Empty crates stay empty until their milestone.
- Data formats are strict (`deny_unknown_fields`). A changed bundle must fail loudly, then we adapt the types on purpose.
- Deck legality is a report (`Vec<DeckProblem>`), not an error. Loading failures are `DataError`.
- Paths inside `rules.toml` are relative to `--data-root` (default: the working directory).
- Every behaviour switch in `rules.toml` gets a test that flips it. Every scripted card gets a rulings test.
- CI runs `cargo fmt --check`, `cargo clippy --workspace --all-targets` with `-D warnings`, and `cargo test --workspace`. Run `scripts/check.sh` before every commit; it fails on the first problem. `cargo test --no-fail-fast` shows every failing binary at once.
- The CI workflow lives in `docs/ci-workflow.yml` until someone with the GitHub `workflow` scope moves it to `.github/workflows/ci.yml`; sessions here cannot push workflow files.
- Evaluate any bot change with `ygo sim` or `tools/ladder.py` (2,000 games, 95% interval) and record the numbers in the plan doc.

## Commands

```sh
scripts/check.sh                       # fmt, clippy -D warnings, tests
cargo run -p ygo-cli -- check-data
cargo run -p ygo-cli -- check-deck data/decks/<deck>.json
cargo run --release -p ygo-cli -- sim data/decks/<a>.json data/decks/<b>.json -n 2000 [--seed S] \
    [--bot-a network|network-search|random|neural:<ckpt>|neural-search:<ckpt>] [--bot-b ...] \
    [--record <dir>] [--threads N] [--iterations N] [--network <file>]
cargo run --release -p ygo-cli -- play --deck data/decks/<deck>.json [--bot network-search] \
    [--bot-deck <file>] [--seed S] [--first me|bot|random] [--record <file>] [--think <seconds>]
cargo run --release -p ygo-cli -- replay <record.jsonl> [--view p0|p1|all] [--turn N]
cargo run --release -p ygo-cli -- train data/decks/*.json [--from <ckpt>] [--out checkpoints/train]   # self-play, gated
    # [--against <decks>] pairs decks instead of mirrors; [--keep-pieces N] Exodia bootstrap (docs/exodia-plan.md)
    # [--add-cards] adds a card table that changes nothing until trained; [--keep-training] trains on from the latest candidate
    # [--patience K] stops after K gates in a row keep the best; a large deck pool is covered over the generations
    # [--gate-iterations N] gates with search on both sides (N evaluations a decision) instead of alone
cargo run --release -p ygo-cli -- gen-decks --out <dir> --count N [--seed S] [--from <decks> --swaps N] [--size 40 --extra 5] [--name P]
    # legal decks for training: random from the whole pool under the ban list, or mutants of --from decks
cargo run --release -p ygo-cli -- imitate <record dirs> --out <ckpt> [--wide|--cards]   # learn from recorded games
cargo run --release -p ygo-cli -- remap-network --old-cards <old cards.json> --from <net> --out <net>   # after cards change: each card keeps its learned vector
cargo run --release -p ygo-cli -- league run --generations 50 [--league league/main.json] [--threads 4]
cargo run --release -p ygo-cli -- league table [--export <dir>]
cargo run --release -p ygo-cli -- build-deck --state build/<run>.json [--style "Exodia"]... [--rounds 20] [--max-minutes 110] [--seed S]
    # deck builder (M8): resumes the state; a changed setting or seed is refused; log in build/<run>.md
cargo run --release -p ygo-cli -- build-deck --state build/<run>.json --report <dir> [--report-games 2000]   # built decks + reports
tools/ladder.py --bot network --opponent random data/decks/*.json
tools/deck_theme.py --theme water --out data/decks/owner_water_40.json <opponent decks>
scripts/build-web.sh [--no-images] [--no-audio]   # browser game into web/play/dist (needs: rustup target add wasm32-unknown-unknown)
python3 -m http.server -d web/play/dist           # play it locally
```

## Engine notes (ygo-engine)

- `Game` is a struct, not a trait; `Shared` (rules + `CardPool`) is built once and held by `Arc`, so a game clone is flat vectors plus a pointer bump. No `Rc`, no `RefCell`, no lifetimes in state.
- Every choice is an `Action`; `legal_actions` enumerates all of them (tribute combinations included) and `apply` refuses anything else. Phases without a decision advance automatically.
- Any Main Deck monster can be Normal Summoned unless its script carries `Tag::CannotNormalSummon`. Every non-Normal card has a script; `crates/ygo-cards/tests/registry.rs` fails if one is missing.
- Work that waits on the players sits on a stack of `Pending` items: response windows, a declared summon before its negation window closes, a declared attack, the damage calculation, a chain to resolve. `advance` works the top item and stops only when a player has a real choice; a window whose player has nothing to activate is passed automatically.
- Between a summon's declaration and its success only speed-3 effects (Counter Traps) may start a chain; other Traps wait for the summon-success window.
- An attack replays (`DecisionKind::Replay`: any legal target, the same one included, or stop) when its target left the field or the defender's number of monsters changed since the declaration (`Pending::DamageStep.monsters`): Scapegoat stops a direct attack.
- Windows open after Sets and position changes, at summon declaration and success, at attack declaration, inside the Damage Step before damage calculation, after battle, after each chain link and after a chain resolves, and at the Standby, Battle-start, Battle-end and End Phases. Trigger and Flip effects are collected when a window opens, in SEGOC order.
- `GameSetup.shuffle = false` keeps decks in listed order for scenario tests; `tests/common/mod.rs` has `stacked`, `shared_with` (rules with one change) and known card ids.
- Tokens (Scapegoat): `special_summon_token` reuses a gone Token instance or appends one, so `instances()` can grow during a game; a Token sent anywhere off the field goes to `Location::Gone` instead (`Event::TokenRemoved`). Code that builds decks from the pool uses `CardStats::is_main_deck`.
- Instance ids are assigned in a seeded random order so an id never reveals a face-down card's identity. Bots get a `PlayerView` (the decider's observation and legal actions); the real game stays private. `PlayerView::sample(seed)` returns a whole game that looks identical to the decider, with every card they cannot see redealt among its owner's hidden places and a fresh RNG; `tests/view.rs` in `ygo-ai` checks this at every decision of random games.
- The observation also carries the attack under way (`attack`), the resolving link a choice belongs to (`resolving`), and for the one answering a question the card it is about (`asked_about`, from `Flow::Ask`/`AskBy`'s `about`; samples keep it).
- Modern-rules state: a Set completes with no negation window; Gate Guardian, the Moths and the Toons use summon procedures (`Action::ProcedureSummon`, `SummonKind::Procedure`, with a summon-negation window); each instance knows whether it was properly summoned (`special_summonable`, `special_summon_properly`, `room_after_leaving`); a `ChainLink` records `card_activation` and the cost's `value`; Field Spells can be Set; optional "When" triggers set `misses_timing`; once-per-turn names and name locks live in `PlayerState` (`use_name_once`, `lock_name_this_turn`) and clear at turn start. `tests/modern_rules.rs` and `tests/card_fixes.rs` in `ygo-cards` show each rule with real cards.
- Speed (2026-11-24, release, one core of this container): 1,501 to 1,701 random games/s, about 300,000 actions/s; the network alone on both sides about 45 to 60 games/s on 4 cores, with search about 1. Wall-clock runs here vary by 15%: compare instruction counts (`valgrind --tool=callgrind`) for small changes. The rarely used hooks (negation, Type changes, immunity, `forbid`) cost nothing in a game whose cards lack them (`Game.hooks`). Profiling showed a third of the time in `observe` and a fifth in allocation; an observation buffer reused across decisions and caching the face-up continuous effects per state are the next wins. Re-measure after engine changes and keep these numbers current.

## Records, bots, league

- A game record is JSON Lines: a header with the full `Rules`, the `GameSetup` and player labels, one line per action, then the result. It replays under its own rules, so `rules.toml` changes never break old records. `GameRecord::note` goes before `apply`.
- Bots implement `ygo_ai::Player`: `choose(&PlayerView) -> Action`; they see only the observation and samples. `NeuralPlayer` (`ygo_ai::neural`) plays the network's most likely action (or samples at a temperature). `MctsPlayer` (`ygo_ai::mcts`) is AlphaZero on single-observer information-set MCTS: per iteration a new sample of the hidden cards, one shared tree, PUCT at every node (`exploration` 0.75) with the network's priors, unvisited positions judged by the network's value, no playouts. Its `MctsSettings` (iterations, default 100, time limit, exploration) are bot settings, not rules; the browser never sets a time limit, so a resumed game replays the bot's choices exactly.
- `ygo_play::bots::Bots` turns `network` (the shipped network, `--network`, default `data/networks/best.bpk`), `network-search` (the shipped search network, `--search-network`, default `data/networks/search.bpk`, else the `network` one), `random`, `neural:<checkpoint>` or `neural-search:<checkpoint>` into a player; the network names need the `neural` feature. `Net::load` finds a file's widths (base, wide, or wide with a card table: `Widths::CARDS`, a learned vector per card read from `Encoded::card_rows`/`action_rows`, the pool index plus 1, 0 for a hidden card; `docs/network-v2-plan.md`). `data/networks/best.bpk` is replaced only by a network that passes the shipping rule (owner, 2026-12-05; `tools/ship_check.py`): against the current one on fresh seeds, alone, the 95% interval above 50% overall and in the non-Exodia mirrors, and with search not clearly below 50%. Self-play can make a network a better guide for the search and a worse player alone, so the search bot ships its own network (owner, 2026-12-21): `data/networks/search.bpk` is replaced only by one that passes the same rule with search on both sides (`tools/ship_check.py --search`).
- `ygo play`, `ygo sim` and the league refuse a deck that fails the check-deck report (cards, ban list, deck rules).
- The league (`ygo_train::league`): agents are decks played by the shared network; the shipped decks are fixed members; two population agents per shipped deck, a hall of fame of 8 and an exploiter a generation; a pair plays once (20 games; deck-out wins count a half); ratings are Glicko-2 (`ygo_train::glicko`), one period a generation; the weakest two population agents leave, never a lineage's last one (`lineage_quota`, owner 2026-11-29), and each is replaced by a mutant of the best living agent of its own lineage (Main Deck swaps from the full pool under the ban list, each new card in the old card's slot: `ygo_deckbuilder::slots::mutate`); a league file without the quota (M7's) keeps the old rule, mutants of the four best lineages. Games come from an `Arena` (`ygo_deckbuilder::arena`; `ygo-cli`'s `BotArena` plays a bot on both sides), so `tests/league.rs` runs leagues with the random bot and checks a resumed league equals a straight run. `sim::play_games` is the quiet game loop both `sim` and the league use; it returns games in game order whatever the threads.
- `PlaySession` and `ReplaySession` hold the logic; `tui.rs` only draws and reads keys, so tests drive sessions and check screens with ratatui's `TestBackend`. Anything shown to a player is rendered from that player's observation (`describe.rs`).

## The browser game (web/play, ygo-wasm)

- The page sends JSON commands to `ygo_wasm::Host::handle` (tests call it natively): `init` (data files and decks; answers the decks, bots, deck rules and each card's copy limit), `start`, `play`, `view`, `card`, `record`, `check_deck`. Its view is built from the human's observation only, so hidden cards never reach the page; a card's id is given only when the human sees it (`tests/host.rs` checks every id against the observation, including each animation step's). A game resumes from its seed and the human's choices.
- It ships the network (`data/network.bpk`), handed to the engine with `ygo_set_network` before `init`; the page answers the wasm-bindgen imports burn's dependencies link (random bytes, the panic message; the rest are stubs that fail by name). `wasm32-unknown-unknown` has no clock: read `Instant` only when a time limit is set.
- Card images load from YGOPRODeck (the URLs in `cards.json`) or first from local copies in `images/` (`scripts/build-web.sh` writes `images/index.json`); an image that fails leaves the card as text; `--no-images` builds an art-free page for anything published. Sounds and music are made in the page with Web Audio (original, nothing copyrighted); files in `audio/` (`draw`, `summon`, `special`, `set`, `flip`, `activate`, `attack`, `hit`, `damage`, `pay`, `gain`, `destroy`, `banish`, `negate`, `turn`, `battle`, `coin`, `shuffle`, `win`, `lose`, `bgm`) replace them by name; `--no-audio` for anything published.
- How it plays (owner, 2026-11-26 to 11-28): moves are made on the cards, and every option is shown as a card (summoned upright, a Set as a card back, an attack on its targets or the Life Points, a position question on the card in each position); every activation first shows a sheet with its card and targets, Activate or Cancel; a chance to respond opens a tray with what is being answered and each card that can answer, and Don't activate; every choice an effect asks names it (`View.choice`) and triggers open a dialog; the opponent's moves since your last decision show in a strip, an attack marks attacker and target. `start` and `play` answer `steps` (a view and its cues after each visible move), which the page animates; an activated Spell or Trap that resolved within one move is first drawn face-up on its zone. Auto-advance (on by default) takes the next phase when only phase moves remain and passes quiet phase-step windows (`View.quiet`). A Settings menu holds music, effects, animation and Auto-advance switches. A deck builder (any of the 536 cards, filters, numbered slots, saved in the browser, export and import in the `decks/*.json` format) feeds the duel setup.
- Checks (Node and Playwright, the page served locally, `IMAGE_DIR` answers image URLs from a local folder): `tools/web_ui_check.js` plays random legal moves only by tapping, confirms every activation on its sheet and cancels the first five, and fails on an unreachable move or an unnamed choice; `tools/web_builder_check.js` drives the deck builder; `tools/web_fx_check.js` plays with animations, sound and Auto-advance on and checks them.

## Writing a card script (ygo-cards)

- One `CardScript` per card id, registered in the module for its group: `spells`, `traps`, `monsters`, `continuous` (the 30 key cards), `tables` (table-driven Equips, Field Spells and boosters), `oneshot`, `reveal`, `fusion`, `ritual`, `monsters_a`, `monsters_b`, `flips`, `toons`, `remaining`, `extra_monsters`, `extra_spells`, `extra_traps` (the EXTRA cards, `tests/extra.rs`) and `psv_monsters`, `psv_spells`, `psv_traps` (Pharaoh's Servant, `tests/psv_*.rs`, helpers in `tests/psv_common`, also used by `tests/extra_2.rs`). Function pointers only, no closures capturing state; everything an effect needs is in `EffectCtx` or read back from the `Game`.
- `Effect::activate(speed, resolve)` for Spells and Traps, `Effect::trigger(mandatory, resolve)` for triggers, `Effect::flip(resolve)` for FLIP effects, `Effect::continuous()` with `modify` or `restrict` for static effects. Override `timing`, `targets`, `cost_choices` and `cost` as needed; set `damage_step: true` for effects that may start inside the Damage Step.
- `timing` sees the open `Window` (its kind and events); `targets` and `cost_choices` enumerate every legal set and the engine turns them into `Activate` actions. A resolution that needs a pick returns `Flow::Choose` (cards) or `Flow::Ask` (labelled options, with `about`: the card a position question places, else `None`) with a continuation; `ChooseBy` and `AskBy` let the other player answer. A trigger that needs facts from its window (Kotodama, Trap Hole) must capture them in `targets`, because the window is gone by resolution.
- Continuous hooks besides `modify` and `restrict`: `on_attack` (attack costs), `attack_lock`, `on_battle_damage`, `replace_battle_destruction`, `lock_position`, `pierce`, `negate` (Jinzo, Imperial Order: `Game::negated`; a negated card's continuous effects, tags, triggers and activations are off, and its chain link resolves without effect), `forbid` (Prohibition: an action is illegal), `race` (DNA Surgery: scripts read Types with `g.race`, never `stats().race`), `spell_immune` and `unattackable` (the Umi monsters), `untargetable` (Lord of D.: activation drops every target set holding such a card, checked only when the effect is activated). `restrict` means "cannot declare an attack"; a card whose text says "cannot attack" also calls `cancel_attack` to stop an attack already declared (Shadow Spell, Spellbinding Circle).
- Tags: `CannotNormalSummon`, `DirectAttacker`, `Toon`, `RevealHands`, `RevealOpponentHand` (The Eye of Truth), `BanishInsteadOfGraveyard`, `HandPlayToll`, `StaysOnField`, `ControlWhileEquipped` (Snatch Steal), `StaysWithoutTarget` (Spellbinding Circle), `OnlyByProcedure` (the Moths: never Special Summoned by another effect), `RevealTurnPlayerHand` (Respect Play), `SecondAttack` (Hayabusa Knight), `StatsSetOrScaled` (Reverse Trap leaves its changes), `NoFaceDownMonsters` (Light of Intervention), `NoTributeSummon` (Sheep Token), `NegatesEffectsOnly` (Imperial Order: negated Spells may still be activated and resolve without effect), the Exodia tags. A face-up Spell or Trap's `EffectKind::Quick` effect may be activated (Ultimate Offering). Effect flags: `once_per_turn`, `damage_step`, `in_standby`, `misses_timing`, `non_targeting` (`targets` only remembers cards the text does not target: Kotodama, Solemn Judgment, Infinite Dismissal, a Ritual Spell's Tributes; untargetable cards stay in its sets). `EffectKind::Procedure` is a summon procedure, not an effect: it never starts a chain.
- Modern text rules for scripts: when the text names no position for a Special Summon, ask it (`positions.rs`: `face_up`, `attack_or_set`) and set `about`; compare current ATK (`g.atk`), never printed ATK; LP costs use `can_pay_lp` (paying all your LP is legal); "Special Summon" effects check `special_summonable` and use `special_summon_properly` only for the card's own proper summon; a cost that must hand a number to the resolution sets `ctx.value`. Choices the text makes on resolution (Polymerization, The Cheerful Coffin) are `Flow::Choose`, not targets.
- A card's `counter` survives leaving the field and resets when it enters the field again. `CardStats.flip` marks Flip monsters; `PlayerState.monsters_to_graveyard` counts this turn's monsters sent from a player's field to their Graveyard (Last Will). `CardInstance.attacks_this_turn` counts attacks and `destroyed_by_battle` names the monster that destroyed a card and the turn (Sword Hunter, Vampire Baby). Off-field cards stay with their owner except a card put face-up into the opponent's Deck (Parasite Paracide) or a borrowed one (Graverobber); `check_invariants` allows exactly those.
- Engine operations for scripts live in `ops.rs` (and a few in `chain.rs` and `battle.rs`): draw, destroy, discard, mill, banish, tribute, special_summon, fusion_summon, ritual_summon, change_control, set_position, flip_face_up, equip, gain_lp, pay_lp, take_damage, add_to_hand, return_to_deck, shuffle_deck, reveal, coin, modify_until_end_phase, negate_activation, negate_summon, look_at (a private look: only the looker's log names the cards), special_summon_token, add_lingering (`StatChangesReversed`, `MustTribute`, `NoBattlePhase`, `NoSummons`), and many more; and queries such as atk, def, race, negated, on_field, attack_targets, special_summonable, can_pay_lp, last_link, current_attack, window. Read `ops.rs` for the full list before adding one.
- Every scripted card gets a rulings test in `crates/ygo-cards/tests`, built on `ygo_engine::testing` (stacked decks, `play`, `next_turn`, `pass_all`, `with_rules`).

## Data formats

`cards.json` carries `"schema_version": 2`, every other file `1`; `ygo-data` rejects any other version (`CARDS_SCHEMA_VERSION`, `SCHEMA_VERSION`). `name` fields next to ids are for humans and are never checked.

- `cards.json`: `{ schema_version, source, sets, count, note, cards: [Card] }`. `count` must equal the array length. Each card has `in_game_index` (LOB, MRD, SRL, PSV or EXTRA: the list it sits under in the owner's game); EXTRA printings add `set_name`. `type` uses YGOPRODeck spelling; Spells and Traps have `null` level, ATK, DEF and attribute, and `race` holds their subtype.
- `tokens.json`: `{ schema_version, source, count, note, tokens: [ { id, name, made_by, race, attribute, level, atk, def } ] }`. Tokens join the engine's pool (`CardStats.token`) but never `CardDb`'s cards or decks.
- `banlist.json`: `{ schema_version, name, updated, default_limit, note, limits: [ { id, name, limit } ] }`. `default_limit` must equal `deck.default_copy_limit` in `rules.toml`; every listed limit must be below it.
- `decks/*.json`: `{ schema_version, name, for, notes, main: [ { id, name, count } ], extra: [ ... ] }`. `for` is `enemy` or `owner` (`tests/real_data.rs`); copy limits count Main and Extra Deck together. A collection file (`{ schema_version, owner, read_from, totals, unique, copies, cards }`) can still be checked against with `--collection`; none ships now.
- `tools/refresh_cards.py [root]` rebuilds `cards.json` (EXTRA names from `data/extra_cards.txt`) and fetches missing images from YGOPRODeck; it never touches the ban list.

## Owner's rules (2026-11-16 to 2026-11-28)

- Modern official rules and modern card text on the classic card pool, with these classic exceptions: one face-up Field Spell on the whole field, shared, a new one from either player destroys the old (`field_spells_on_field = 1`; 2 is modern); nobody draws on their own first turn (`first_player_skips_draw`, `second_player_skips_draw`; Pot of Greed and Graceful Charity still draw).
- Turn 1: the first player may summon, Set and activate, but not attack (`first_player_can_attack = false`).
- Hand (owner, 2026-12-18): both players start with 6 cards (`opening_size = 6`; 5 is official); no cap during a turn; the turn player discards down to 6 in their own End Phase (`hand_limit_check = "end_phase"`, the modern rule; `"after_draw"` was the rule from 2026-11-20). Pot of Greed may take a hand to 7 or more for the rest of the turn. Six phases: Draw, Standby, Main 1, Battle, Main 2, End. Normal Summons, Sets, Special and Tribute Summons are allowed in Main Phase 2 (`summon_in_main_phase_2 = true`).
- Spells and Traps: no per-turn count, only the 5 zones. A Trap cannot be activated in the turn it was Set (`trap_activation_turn_set = false`). Spells may target a monster Set this turn (`spell_target_monster_set_this_turn = true`).
- Flip and Special Summons have no per-turn count (config keys, may change). Fusion and Ritual Summons are allowed (`fusion_summons`, `ritual_summons`).
- Revival follows the card text: Monster Reborn revives almost anything, except monsters that must first be summoned a certain way and were not (Ritual, Fusion, Toons, Gate Guardian, Harpie Lady Sisters, Wall Shadow), and monsters that "can only be Special Summoned" one way (Larvae Moth, Great Moth: `Tag::OnlyByProcedure`, never revived).
- Cyber Jar Special Summons as many revealed monsters as the summon settings allow, controller's choice, rest to the hand. Toons play by the modern text.
- Card text: both modern and original 2002 text are wanted; `cards.json` holds only modern text, so `text_version = "original_2002"` needs a second data source, keyed by id, before it can do anything. Scripts whose rulings differ by printing (Sangan, Witch of the Black Forest) must branch on this key once it exists.
- Ban list (owner, 2026-12-18: the game's limits, the red 1s and 2s of `docs/game-card-index.txt`): 28 cards at 1 (Swords of Revealing Light, Monster Reborn, Pot of Greed, the five Exodia pieces, Dark Hole, Raigeki, Change of Heart, Sangan, Witch of the Black Forest, Mirror Force, Upstart Goblin, Snatch Steal, Confiscation, Delinquent Duo, The Forceful Sentry, Painful Choice, Cyber Jar, Card Destruction, Premature Burial, Jinzo, Call of the Haunted, Ceasefire, Limiter Removal, Imperial Order) and 4 at 2 (Heavy Storm, Backup Soldier, Nobleman of Crossout, Morphing Jar #2), for every player. No Exodia stall deck (too strong), except the owner's own Exodia deck (`owner_exodia_40`, 2026-12-03).
- Deck search counts deck-out wins as draws and rejects self-locking decks (a deck should win by playing).
- Deck-out is a loss.
- The browser board follows the owner's playmat: per side, Field | 5 Monster zones | Graveyard above Extra Deck | 5 Spell & Trap zones | Deck.
- Bot thinking time against a human is a bot setting, not a rule.
- VR games cannot be exported; human games come only from this project's CLI and browser.
- Training hardware: likely NVIDIA (the owner's machine); long training runs belong there.

## Still open

- Fixed decks (2026-12-18): the owner is sending their save slots; slots 1 and 3 are in. With two shipped decks the league has two fixed members and `tools/ship_check.py` one non-Exodia mirror (slot 3). Slot 3's style has no rule until the owner gives one.
