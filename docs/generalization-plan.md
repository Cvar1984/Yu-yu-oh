# Generalization: a network that plays any deck (2026-12-18)

The owner's goal: a bot that finds good card combinations for any type of
deck. The deck builder (M8, `ygo build-deck`) already searches a style for a
stronger deck, but it judges a deck by how the network plays it. The
network was trained on 12 built decks (now removed) under a 5-card hand.
This plan trains it to play any legal deck under the current rules until it
stops improving, then uses it for deck building.

Owner, 2026-12-18: CPU only for now (this container: 4 cores, no GPU; the
network runs on burn's pure-Rust `flex` backend).

## Steps

1. **A varied deck source.** `ygo gen-decks` writes legal decks: random
   decks from the whole pool under the ban list (`slots::random_deck`: each
   draw a card the deck may still hold, in 1 to its remaining copies, plus
   random Extra Deck cards), or with `--from` mutants of given decks
   (`slots::mutate`, `--swaps` Main Deck cards each). Seeded: the same
   command writes the same decks.
2. **Held-out decks** (`data/bench/`, committed, never trained on): 16
   random decks (`--seed 9001`), 4 mutants of slot 1 (Exodia) and 4 of
   slot 3 with 10 swaps each (`--seed 9002`, `9003`). None equals a
   training deck (checked).
3. **Training decks** (`build/pool/`, git-ignored, rebuilt by the commands
   below): 60 random decks, 10 mutants of each slot at 5 swaps and 10 at
   12, and the two slots: 102 decks.
4. **Training to a plateau.** `ygo train` pairs every training deck with
   every other (10,404 pairs). Two changes make a large pool work:
   - the self-play schedule (`train::schedule`) takes the pairs in a
     seeded order and goes on each generation where the last stopped, so
     the pool is covered over the generations, each pair equally often,
     each player first in turn;
   - the gate plays an evenly spaced subset of the pairs when there are
     too many for its games (`train::gate_pairs`: at least 2 games per
     thread on each side), the same subset every generation, both sides of
     each pair.
   `--patience K` stops the run after K gates in a row keep the best.
   Peak: 3 failed gates in a row, and less than 1 point gained on the
   held-out decks since the last promotion.
   Before self-play, the value head is calibrated on the new decks (games
   of the network alone, then `ygo imitate --from`): see "Training runs"
   below for why.
5. **Ship** with `tools/ship_check.py` against the current network, and
   report the held-out results.
6. **Deck building** with the new network: `ygo build-deck` per style.

Commands:

```sh
ygo gen-decks --out data/bench --count 16 --seed 9001 --name bench-random
ygo gen-decks --out data/bench --count 4 --seed 9002 --from data/decks/owner_exodia_40.json --swaps 10 --name bench-exodia
ygo gen-decks --out data/bench --count 4 --seed 9003 --from data/decks/owner_slot3_40.json --swaps 10 --name bench-slot3
ygo gen-decks --out build/pool --count 60 --seed 1 --name random
ygo gen-decks --out build/pool --count 10 --seed 2 --from data/decks/owner_exodia_40.json --swaps 5 --name exodia-5
ygo gen-decks --out build/pool --count 10 --seed 3 --from data/decks/owner_exodia_40.json --swaps 12 --name exodia-12
ygo gen-decks --out build/pool --count 10 --seed 4 --from data/decks/owner_slot3_40.json --swaps 5 --name slot3-5
ygo gen-decks --out build/pool --count 10 --seed 5 --from data/decks/owner_slot3_40.json --swaps 12 --name slot3-12
cp data/decks/*.json build/pool/
```

## Results

### Baseline: the shipped network on the held-out decks

The shipped network (2026-12-05) against random, the same deck on both
sides, 250 games a deck (`tools/ladder.py --bot network --opponent random
--games 250 --seed 31000000 data/bench/*.json`): **92.57% ±0.66** over
6,000 games. By group: the Exodia mutants 81.2 to 88.8%, the slot 3
mutants 97.2 to 99.6%, the random decks 66.0% (bench-random-012) to 99.6%.

### An engine bug the new decks found

The first baseline run stopped on a panic (`a free zone was checked when
the summon was offered`, bench-exodia-003, seed 31000248). A player
declared a summon with one free zone and chained Horn of Heaven to it; the
opponent negated Horn with Seven Tools of the Bandit; in the window that
reopened after that chain, the summoner activated Scapegoat (a speed-2
Quick-Play Spell), which filled the last zone before the summon succeeded.
Between a summon's declaration and its success only Counter Traps may
start a chain, and that now holds after a chain there resolves too
(`chain.rs`, `response_actions`; the test
`a_chain_that_spares_a_declared_summon_leaves_only_counter_traps_until_it_succeeds`
in `ygo-cards/tests/remaining.rs` fails without the fix).

Afterwards, random bots on every new deck found no other panic: each of
the 126 bench and training decks in a mirror (300 games each, 37,800
games), and 400 more random decks (`--seed 777`) each against another
(150 games each, 60,000 games).

### Training runs and why the first ones failed

All runs: `ygo train <pool> --against <pool> --keep-training --games 576
--patience 3`, gates alone against the run's best (at first the start
network), 2,000 games each.

| Run | Start | Pool | Epochs | Rules | Gates |
| --- | --- | --- | --- | --- | --- |
| `any` | shipped | 102 decks | 2 | current | 46.0% (then the container restarted) |
| `any-2` | shipped | 102 decks | 1 | current | 49.9%, 47.2%, 46.1%: stopped |
| `any-3` | shipped | 42 (mutants and slots) | 1 | current | 44.0% (stopped by hand) |
| `any-old` | shipped | 42 (mutants and slots) | 1 | 5-card hand, after-draw limit | 45.8% (stopped by hand) |

Every candidate lost to the network it came from, while Network v2 run 2
(the 12 built decks of the time, the same recipe) gated 50.7% to 53.0%.
Neither the pool nor the epochs nor the hand rules explained it. What did:
before training, the shipped network's value error on these games was
1.13 to 1.45 (mean squared error against +1 or -1; always guessing 0 scores
about 1.0). It judged most positions won for the player deciding (1 + 0.67²
= 1.45), so its search was steered by a wrong value, and the policy learned
from that search's visits got worse each generation. Its own play was not
the problem: on the held-out decks it beats random as well as before.

The card table is part of the story but not the cause: the 121 cards of
the old training decks have trained vectors (rms 0.152), the other 416
still their random start (rms 0.098, started at 0.1). Zeroing those 416
changed nothing measurable (92.35% against random; 50.47% ±1.27 against
the shipped network on the held-out decks).

**Calibration** (`checkpoints/calib/calib.bpk`, git-ignored): 2,000 games of
the shipped network alone on both sides over 500 random pairs of the
training pool (4 games each, seeds 70,000,000 + 100 a pair,
`records/calib`), then `ygo imitate records/calib --from
data/networks/best.bpk --epochs 2 --learning-rate 3e-4 --seed 7`: held-out
value error 1.127, then 0.633, then 0.591; agreement with its own moves
100%, then 95.1%, 95.3%. On the held-out decks against the shipped network:
alone 47.57% ±1.26 (6,000 games, seed 33,000,000); **with search on both
sides 56.67% ±4.43** (480 games, 20 a deck, seed 34,000,000). The search is
what a better value helps, and it now beats the shipped network's search.

**Self-play from the calibrated network** (`any-4`: `ygo train build/pool/*.json
--against build/pool/*.json --from checkpoints/calib/calib.bpk
--keep-training --generations 20 --games 576 --epochs 1 --patience 3 --seed
64000000`): gates against the calibrated network 52.0%, 50.5%, 50.5% (each
±2.2), then the patience rule stopped it: the plateau of this recipe on this
container. Held-out value error stayed at 0.56 to 0.62.

On the held-out decks (`data/bench/`), the same seeds for every network:

| Network | Alone against random (6,000 games) | Alone against the shipped network (6,000) | Search against its search (480) |
| --- | --- | --- | --- |
| shipped (2026-12-05) | 92.57% ±0.66 | | |
| calibrated | | 47.57% ±1.26 | 56.67% ±4.43 |
| `any-4` generation 1 | **94.27% ±0.59** | 49.80% ±1.27 | 53.96% ±4.46 |
| `any-4` generation 3 | | 49.43% ±1.27 | |

Generation 1 plays any deck better than the shipped network against random
(the intervals do not overlap; bench-random-012 66.0% to 90.0%), and its
search is ahead of the shipped network's, but alone it only ties the
shipped network, so it fails the shipping rule (alone, the 95% interval
above 50%). `data/networks/best.bpk` stays; the owner decides.
