# Network v2 plan: a network that knows each card

Status (2026-12-05): steps 1 to 3 done. The card-table network from run 2
(generation 4) passed the owner's shipping rule and is now
`data/networks/best.bpk`; the network it replaced is kept as
`checkpoints/wide-shipped.bpk` (git-ignored). Next: step 4, the M8 plan.
The decision and its alternatives: `docs/adr/0001-network-card-identity.md`.

## Owner's answers (2026-12-05)

- Goal: a network good at playing, understanding and choosing cards: both
  the choices inside a duel and building decks (M8, the deck builder, which
  uses this network to judge decks).
- The network gets a learned vector per card (a new network; the shipped
  one is replaced only past the M6 gate).
- Training runs here, on this container's 4 CPU cores.

## Why

The network reads a card only through its features (kind, subtype, Level,
ATK/DEF, Attribute, Type, effect kinds, speed, hooks, tags, place,
position), never which card it is (`ygo-ai/src/encode.rs`). Measured
2026-12-05 (each Main Deck card encoded in the viewer's Deck): the 509 Main
Deck cards give only 370 distinct encodings, and **162 cards share an
encoding with another card**, in 23 groups. The largest: 32 Normal Spells
look the same (Raigeki, Dark Hole, Pot of Greed, Graceful Charity, Painful
Choice, Card Destruction, Heavy Storm, Polymerization, Upstart Goblin...);
18 Normal Traps (Mirror Force, Waboku, Jar of Greed, Magical Hats, Ceasefire...);
17 targeting Normal Traps (Trap Hole, Dust Tornado, Backup Soldier...); 18
Equips; 13 Field Spells; 10 targeting Spells (Change of Heart, Monster
Reborn, Nobleman of Crossout, De-Spell...). The network can only tell them
apart from what happens after they are played. This is the "understanding
cards" gap.

Two more lessons from the runs so far:
- The value head is the weak part (value error 0.76 to 0.98 on a scale where
  always guessing 0 gives 1.0).
- Training on a narrow set of games forgets the rest: the Exodia run
  (`docs/exodia-plan.md`) learned Exodia but fell to 47.4% ±1.9 in the
  other decks' mirrors.

## Steps

1. **Card identity in the network.** `encode` also gives each card vector
   its card's row (the card's index in the engine's pool plus 1; 0 for a
   hidden card, whose identity the viewer does not know) and each action
   the rows of its subject, its first target and its first cost. The
   network holds a learned table of 1,024 rows by 32 (rows past the pool
   are never used; row 0 learns "unknown"), and adds a projection of the
   row's vector to the first card layer and to the action layer. Features
   stay, so similar cards still share what they have in common. Old files
   (no table) still load and play as before. The rows follow the engine's
   pool (the cards and the Token sorted by id): a card added to or removed
   from the data moves the rows after it, so it needs a new network (or a
   remap of the table), and a test pins the order. Tests: encode gives
   every visible card its row and hidden cards 0, never a hidden card's id
   (a sample that looks the same gives the same rows); two cards with one
   encoding now differ; a file round-trips.
2. **Bootstrap.** The new network learns the shipped network's play: games
   of the shipped network on both sides, every deck against every deck
   (the 12 shipped decks, 144 pairs, mirrors included), recorded, then
   `ygo imitate --cards` from scratch (a new `Widths::CARDS` network). Measured: agreement with the
   shipped network on held-out decisions, value error, and the new network
   alone against the shipped one alone (expected about even).
3. **Broad self-play.** `ygo train --from` the bootstrap, every deck
   against every deck (`--against` with all 12, so nothing is forgotten),
   the Exodia rule for the first 2 generations (it acts only on a player
   whose Deck holds Exodia), the M6 recipe otherwise, in runs of 6
   generations here (about 5 hours each). After each run: the run's best
   against the shipped network, both alone, fresh seeds, every deck's
   mirror and every pairing; it replaces `data/networks/best.bpk` only if
   the 95% interval lies above 50% overall **and** in the mirrors of the
   non-Exodia decks (the owner's rule from the Exodia run). Also with
   search on both sides, and the Exodia deck's numbers as before.
4. **Choosing cards: M8, the deck builder**, with its own plan
   (`docs/m8-plan.md`) once a network has shipped from step 3; its gate is
   the owner's (2026-11-29): in a league, the builder's best deck of each
   style ranks above that style's fixed deck.

## Report

**Step 1** (`aa872ef`): as above. Cost, measured 2026-12-05 on one thread
(E3 Removal against E4 Big Beatdown, each network on both sides, 200 games,
two runs): the shipped wide network 2,282 and 2,243 actions/s, the card-table
network 1,987 and 1,874 (about 15% slower a decision); callgrind over 3 games:
3.06M instructions an action against 3.37M (10% more). Its games run longer in
actions (146 against 127 a game, the same 19.3 turns), so games per second fall
more (18 against 12 to 14).

**Step 2** (2026-12-05): 8,640 games of the shipped network on both sides, 60
for each of the 144 ordered deck pairs (seeds 7,100,000 + 1,000 per pair,
`records/v2-bootstrap`, git-ignored, 119 MB), then
`ygo imitate --cards --epochs 4 --seed 5` from scratch:
1,046,428 training decisions, 115,721 held out (one game in ten), 34 to 36
minutes a pass on one core.

| Pass | Loss | Held-out agreement | Value error |
| --- | --- | --- | --- |
| before | | 48.0% | 1.000 |
| 1 | 0.883 | 93.5% | 0.764 |
| 2 | 0.775 | 94.3% | 0.771 |
| 3 | 0.759 | 94.4% | 0.840 |
| 4 | 0.743 | 94.8% | 0.758 |

The result, `checkpoints/v2/imitate-1.bpk` (4,382,720 bytes against the
wide network's 4,118,020), alone against the shipped network alone, every
deck's mirror, 250 games a deck on fresh seeds (9,400,000 + 1,000 per deck):
**46.53% ±1.78** over 3,000 games (42.0% Pyro to 50.0% Dragon; no deck above
50%). As with the wide bootstrap (47.3% ±2.2 before its self-play), the
student trails its teacher; self-play is what lifted that one past it.

**Step 3, run 1** (2026-12-05): `ygo train <12 decks> --against <12 decks>
--from checkpoints/v2/imitate-1.bpk --generations 6 --games 576
--keep-pieces 2 --seed 43000` (4 games per ordered pair a generation; the M6
recipe otherwise), 19 to 22 minutes of self-play a generation, 2 to 7 of
training, 3 hours 30 minutes in all.

| Generation | Exodia rule | Decisions | Value error after | Gate (alone against alone) |
| --- | --- | --- | --- | --- |
| 1 | on | 76,590 | 0.748 | 50.5% ±2.2, kept |
| 2 | on | 80,820 | 0.890 | 52.0% ±2.2, kept |
| 3 | off | 78,618 | 0.831 | 51.5% ±2.2, kept |
| 4 | off | 83,098 | 0.743 | 50.9% ±2.2, kept |
| 5 | off | 84,947 | 0.580 | 50.2% ±2.2, kept |
| 6 | off | 76,946 | 0.717 | 52.0% ±2.2, kept |

No candidate passed the gate, so each one restarted from the bootstrap and
gains could not add up. Every candidate scored a little above it (50.2% to
52.0%). The gate plays both networks alone, so it never uses the value head,
and generation 5's value error (0.580, the best of any network here so far)
cannot show there. With search on both sides (100 iterations, against the
shipped network's search, every deck's mirror, 50 games a deck, seeds
9,600,000 + 1,000 per deck):

| Network | Against the shipped network's search | Exodia mirror |
| --- | --- | --- |
| bootstrap (`imitate-1`) | 43.50% ±3.97 (600 games) | 38% |
| run 1, generation 5 | 47.00% ±3.99 (600 games) | 64% |

Self-play improved the search's play by about 3.5 points (the same seeds;
not significant on its own), most of it in the Exodia mirror. Both still trail
the shipped network, so nothing ships. Reported to the owner before the next
run.

**Owner's answers (2026-12-05) for run 2:**
- Warm start: the shipped network's weights with a card table added whose
  projections start at zero (`Net::with_card_table`, `ygo train
  --add-cards`), so it starts exactly as strong as the shipped network
  (`tests/neural.rs` checks the outputs are identical), instead of the
  imitation bootstrap that started 3.5 to 6.5 points behind.
- Keep training: each generation plays and trains from the latest candidate
  (`ygo train --keep-training`), so gains add up; the in-run gate still
  decides the run's `best.bpk`.
- Shipping rule: alone against the shipped network alone, fresh seeds, the
  95% interval above 50% overall and in the 11 non-Exodia mirrors, **and**
  with search on both sides (600 games, every deck's mirror) a result not
  clearly below 50% (its 95% interval reaches 50%). `tools/ship_check.py`
  runs exactly this.

**Step 3, run 2** (2026-12-05): `ygo train <12 decks> --against <12 decks>
--from data/networks/best.bpk --add-cards --keep-training --generations 6
--games 576 --keep-pieces 2 --seed 44000`, 3 hours 30 minutes. Each gate is
the candidate against the run's best (at first the shipped network with a
silent table, which plays exactly as the shipped one), both alone, over the
144 pairings.

| Generation | Exodia rule | Decisions | Value error after | Gate (alone against alone) |
| --- | --- | --- | --- | --- |
| 1 | on | 66,627 | 0.742 | **52.3% ±2.2, promoted** |
| 2 | on | 72,230 | 0.879 | 51.0% ±2.2, kept |
| 3 | off | 63,695 | 0.929 | 52.2% ±2.2, kept |
| 4 | off | 73,005 | 0.842 | **53.0% ±2.2, promoted** |
| 5 | off | 72,547 | 0.740 | 50.7% ±2.2, kept |
| 6 | off | 64,321 | 0.641 | 48.4% ±2.2, kept |

Building on the latest candidate let generations 2 and 3 carry their
training into generation 4 although neither passed its own gate. The run's
best is generation 4.

**The shipping rule**, generation 4 against the shipped wide network
(`tools/ship_check.py`, seeds 9,800,000 and up, which no run trained on):

| Check | Result | Needed |
| --- | --- | --- |
| Alone, overall (every mirror, 250 games a deck, and each side of the 11 Exodia pairings, 125 games) | **54.95% ±1.29** (5,750 games) | above 50% |
| Alone, the 11 non-Exodia mirrors | **54.13% ±1.86** (2,750 games) | above 50% |
| Search on both sides, every mirror, 50 games a deck | **52.67% ±4.00** (600 games) | reaches 50% |

It passes. Alone, the mirrors range from 48.2% (E2 Special Summon) to 58.8%
(E1 Toon and Exodia); E6 Gate Guardian 58.0%, EARTH 57.6%, E5 DARK Plasma
57.2%. The Exodia pairings pool to 55.42% ±1.86 (the deck facing Exodia
wins 66% to 94%; playing Exodia, 10% to 46%). With search, 42% (WATER) to
66% (Gate Guardian) per deck over 50 games each.

Shipped 2026-12-05: `data/networks/best.bpk` is generation 4 (`Widths::CARDS`,
4,382,720 bytes). `scripts/check.sh` passes (the tests that read the shipped
network now expect a card table), and the browser game plays on it:
`scripts/build-web.sh --no-images --no-audio` (page 8.3 MB, `ygo.wasm`
3.8 MB) and `tools/web_ui_check.js` over 2 whole games against the
`network` bot, 59 moves through the page, no page errors.

Each step is committed with its numbers here; a step that does not help is
reported as such before the next starts.
