# Network v2 plan: a network that knows each card

Status (2026-12-05): owner's answers below; step 1 done (`aa872ef`, the
decision and its alternatives in `docs/adr/0001-network-card-identity.md`);
step 2 under way.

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
  clearly below 50% (its 95% interval reaches 50%).

Each step is committed with its numbers here; a step that does not help is
reported as such before the next starts.
