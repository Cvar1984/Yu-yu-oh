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

### Training on the owner's two decks, and the network shipped (2026-12-19)

Owner, 2026-12-19: "continue teaching it to play both of my deck". `ygo train
data/decks/owner_exodia_40.json data/decks/owner_slot3_40.json --against
<the same two> --from checkpoints/any-4/gen-1.bpk --keep-training
--keep-pieces 2 --generations 20 --games 576 --epochs 1 --patience 3 --seed
65000000` (`checkpoints/owner`; 144 games per ordered pair a generation, the
Exodia bootstrap rule in generations 1 and 2):

| Generation | Decisions | Value error after | Gate (alone against the run's best) |
| --- | --- | --- | --- |
| 1 | 115,622 | 0.899 | **52.5% ±2.2, promoted** |
| 2 | 95,008 | 0.994 | 51.9% ±2.2, kept |
| 3 | 71,621 | 0.853 | **52.4% ±2.2, promoted** |
| 4 | 76,827 | 0.781 | 51.3% ±2.2, kept |
| 5 | 74,270 | 0.803 | **57.2% ±2.2, promoted** |
| 6 | 61,185 | 0.806 | 48.1% ±2.2, kept |
| 7 | 80,222 | 0.704 | 47.2% ±2.2, kept |
| 8 | 73,440 | 0.816 | 49.5% ±2.2, kept; the run stopped (`--patience 3`) |

Generation 5 against the network shipped 2026-12-05, fresh seeds
(`tools/ship_check.py checkpoints/owner/gen-5.bpk --seed 9950000
--mirror-games 1000 --exodia-games 250 --search-games 100`; with one
non-Exodia deck left, 250 mirror games leave an interval of ±6, too wide to
judge, so the mirrors got 1,000 games):

| Alone against alone | Result |
| --- | --- |
| Exodia mirror (1,000) | 58.9% |
| slot 3 mirror (1,000) | **54.50% ±3.09** |
| new plays slot 1 against slot 3 (250) | 29.6% (the shipped network on both sides: 8.2%) |
| new plays slot 3 against slot 1 (250) | 90.8% |
| overall (2,500) | **57.40% ±1.94** |
| with search, both mirrors (200) | 46.00% ±6.91 (not clearly below 50%) |

It passes the shipping rule and replaced `data/networks/best.bpk`; the
earlier one is kept as `checkpoints/v2-shipped.bpk` (git-ignored). Generation
3, checked earlier with 250 mirror games, passed overall (55.20% ±3.56) but
not the slot 3 mirror's interval (52.8% ±6.19). After generation 5 three
gates in a row kept the best and the run stopped (about 4.6 hours in all):
generation 5 is this setting's plateau on the owner's two decks. Each
candidate trains on from the one before it (`--keep-training`), and none of
the three came within the gate's interval of beating generation 5.

### Why self-play stalled on the owner's decks, and more search (2026-12-21)

A second run trained every candidate from the shipped network instead of from
the last candidate (`checkpoints/owner-2`, no `--keep-training`, otherwise the
same settings, seed 66000000). It got worse with every generation, although
each started from the same weights:

| Generation | Training samples (buffer of 3 generations) | Gate |
| --- | --- | --- |
| 1 | 53,077 | 47.9% ±2.2, kept |
| 2 | 106,631 | 42.2% ±2.2, kept |
| 3 | 160,794 | 38.2% ±2.1, kept; stopped |

Only the amount of the search's games grew, so learning the search's choices
made the network worse: the search no longer improved on the network.
Measured on fresh seeds, the shipped network with search against itself
alone, mirrors on the owner's decks, 200 games each:

| Search steps per decision | Exodia mirror | Slot 3 mirror | Both (400) |
| --- | --- | --- | --- |
| 100 (`tools/ladder.py`, seed 67000000) | 45.0% ±6.9 | 57.0% ±6.9 | 51.00% ±4.90 |
| 400 (`ygo sim --iterations 400`, seed 67000000) | 57.0% ±6.9 | 59.5% ±6.8 | 58.25% ±4.83 |

At 100 steps the search is no better than the network it guides, so
AlphaZero has nothing to learn; at 400 it is. The next run
(`checkpoints/owner-3`, seed 68000000) is the second run's settings with
`--iterations 400`; its self-play costs about four times as much.

The 400-step run (`checkpoints/owner-3`) lost its first two gates too (45.9%
±2.2, 39.7% ±2.1) and was stopped. So were a run with `--learning-rate 1e-4`
(`checkpoints/owner-4`, 38.8% ±2.1) and one without the Exodia bootstrap rule
(`checkpoints/owner-5`, 41.2% ±2.2). Every first generation trained from the
shipped network has lost its gate. A control, the shipped network trained one
epoch at a learning rate of 1e-9 (`ygo imitate`), plays exactly like it, so
the save, load and training path is sound: what the candidates learn is
worse. Split by deck pairing (each candidate alone against the shipped
network, 250 games each, seed 70000000), the loss sits mostly in the Exodia
mirror:

| Candidate | Exodia mirror | Exodia against slot 3 | Slot 3 against Exodia | Slot 3 mirror |
| --- | --- | --- | --- | --- |
| shipped network against itself | 50% | 22.0% | 77.6% | 50% |
| 400 steps, bootstrap rule (owner-3 gen 1) | 34.0% | 23.6% | 71.6% | 52.4% |
| learning rate 1e-4, bootstrap rule (owner-4 gen 1) | 29.2% | 16.8% | 66.8% | 44.8% |
| no bootstrap rule (owner-5 gen 1) | 32.4% | 16.4% | 69.6% | 45.2% |
| control (learning rate 1e-9) | 50.4% | | 77.6% | |

In the Exodia mirror the shipped network beats each candidate mostly on Life
Points, not by Exodia. Learning from the search's Exodia games, at 100 or 400
steps, makes the network's own Exodia play worse; with 400 steps the slot 3
games no longer hurt.

### The candidates are better with search (2026-12-21)

A run on slot 3 games only (`checkpoints/owner-6`: slot 3 against slot 3 and
against slot 1, 400 steps) lost its first gate as well (46.1% ±2.2): alone it
held the slot 3 mirror (49.6%) and lost where Exodia played (69.2% against
77.6%, 15.6% against 22.0%). Yet the 400-step search is far stronger than
the network alone in those games (200 each, seed 73000000): slot 3 against
slot 1 84.5% ±5.0 (alone against alone 77.6%), slot 1 against slot 3 45.5%
±6.9 (22.0%, with 86 Exodia wins).

So the candidates were judged with search, the way `network-search` plays
(100 steps on both sides, 100 games a pairing, seed 74000000):

| Network with search against the shipped network with search | Exodia mirror | Slot 1 against slot 3 | Slot 3 against slot 1 | Slot 3 mirror |
| --- | --- | --- | --- | --- |
| shipped network against itself | 50% | 28.0% ±8.8 | 78.0% ±8.1 | 50% |
| owner-3 gen 1 (400-step self-play) | **76.0% ±8.4** | 39.0% ±9.6 | 88.0% ±6.4 | **63.0% ±9.5** |
| owner-3 gen 2 | **70.0% ±9.0** | | | **62.0% ±9.5** |

With search the first candidate is better in every pairing (66.5% of 400
games, where the shipped network scores 51.5%), while alone it is worse
(45.9%). Self-play improves the network as the search's guide (its value and
its priors) and hurts it as a player on its own; the gate and the shipping
rule judge it alone, so they threw these networks away. The `network` bot
(alone) is the default opponent in `ygo play` and the deck builder's player,
so which network to ship is the owner's call.

### The search bot's own network, shipped (2026-12-21)

The owner chose two networks (`network` alone keeps `best.bpk`;
`network-search` plays with `data/networks/search.bpk`) and a gate with search
(`ygo train --gate-iterations N`). Owner-3 generation 1 against the shipped
network, both searching at 100 steps, fresh seeds (`tools/ship_check.py
checkpoints/owner-3/gen-1.bpk --search --seed 9990000`):

| With search against with search | Result |
| --- | --- |
| Exodia mirror (250) | 73.2% |
| slot 3 mirror (250) | **61.20% ±6.04** |
| new plays slot 1 against slot 3 (125) | 35.2% (the shipped network against itself: 28.0%) |
| new plays slot 3 against slot 1 (125) | 76.8% (78.0%) |
| overall (750) | **63.47% ±3.45** |

It passes the rule with search and is `data/networks/search.bpk`. The browser
game loads both networks, and a whole game against `network-search` played by
tapping (`tools/web_ui_check.js` with that bot) showed no errors.

Training then went on from the search network with the search gate
(`checkpoints/search-1`: the owner's two decks, all four pairings,
`--from data/networks/search.bpk --iterations 400 --gate-iterations 100
--gate-games 1000 --patience 3 --seed 75000000`, each candidate from the
best):

| Generation | Decisions | Gate (both searching, 1,000 games) |
| --- | --- | --- |
| 1 | 59,345 | 49.9% ±3.1, kept |
| 2 | 61,045 | 48.5% ±3.1, kept |
| 3 | 59,856 | 52.4% ±3.1, kept; stopped |

Unlike the gates judged alone, no candidate got worse, but none was clearly
better: `data/networks/search.bpk` is this method's plateau on this CPU (576
games a generation, about 2 hours each). More games a generation, on the
owner's GPU machine, is the next step.

## Any setup, again (2026-12-26)

The owner beat the search bot with their Exodia deck on turn 5 (the bot
judged its chances 62 to 65% a turn before) and asked for one network that
builds a deck and plays against any setup. No specialist for one deck.

What we found, the networks alone on `data/bench` (the same deck on both
sides, seeds 102000000 to 107000000):

| Decks | Shipped `best.bpk` against the one before it (2026-12-19) |
| --- | --- |
| 24 random piles and mutants (6,000 games) | **40.2% ±1.2** |
| 16 random piles (3,200) | 37.5% ±1.7 |
| 16 decks filled around six random cards (3,200) | 48.7% ±1.7 |
| 8 mutants of the owner's (1,600) | 46.6% ±2.4 |

So learning on eight decks kept its playing on those and lost it elsewhere,
and `tools/ship_check.py`, which looked only at the owner's two decks, called
it as strong. The check now judges the held-out decks too.

**Trial on the phone**: 2,800 games of the 2026-12-19 network alone over 700
random pairs of 163 varied decks (`build/pool-wide`: `gen-decks` seeds 201 to
208, the shipped decks), then `ygo imitate records/wide --from
data/networks/best.bpk --epochs 2 --learning-rate 3e-4 --seed 7`
(`checkpoints/wide-1.bpk`, git-ignored):

| Test | Result |
| --- | --- |
| Alone against `best.bpk`, random piles (3,200) | 61.1% ±1.7 |
| With search against `search.bpk`, 40 held-out decks (800) | 50.3% ±3.5 |
| `best.bpk` in that test, the first 24 decks (480) | 46.8% ±4.5 |
| The 2026-12-19 network in that test, 40 decks (800) | 46.1% ±3.5 |
| Its own deck, 100 games (`best.bpk`'s: 80.0% ±7.8) | 40.0% ±9.6 |

Varied decks bring the playing back in 35 minutes, and one network can keep
up with the separate search network; but learned alone, playing makes it
forget the picks. So the next Kaggle session trains both at once on the 163
decks: 30 rounds of `--keep-playing` with the 2026-12-19 network as teacher,
then its own search games against `search.bpk`. `play_alone` teaches the
game's result as the value again, not the teacher's own.

**Faster first (2026-12-27)**: before that session the slow parts were
measured and rewritten, with 2,000 recorded games staying byte for byte the
same.

| Part | Before | After |
| --- | --- | --- |
| 8 games with search on both sides, one phone core | 16.1 s | 3.4 s |
| 300 games of the network alone, one phone core | 2.23 s | 0.68 s |

`Judge` reads decisions in short (`encode::Decision`) and keeps what each
card adds; the engine asks the costly negation question last; the `ygo`
binary uses `mimalloc`. Training batches are prepared ahead on every core
(`imitation::ahead`); what that brings on the GPU is not measured yet. The
job tries batches of 128 to 1,024 at its start and takes the fastest that
learns as well as 128. Hand-written assembly was not needed: the compiler
already turns the network's inner loops into vector instructions.

**All shipped networks on the same games (2026-12-27)**: alone, mirrors of the
40 held-out decks, the same seeds for every network, against the 2026-12-19
network (2,000 games each, ±2.2):

| Network | Held-out decks |
| --- | --- |
| 2026-11-25, first | 47.6% |
| 2026-11-25, wide | 55.3% |
| 2026-12-05, card table (`fb98b8d`) | 56.5% |
| 2026-12-19, the owner's two decks (`b91171a`) | 50% (the yardstick) |
| 2026-12-21, `search.bpk` | 42.6% |
| 2026-12-26, `best.bpk` | 45.0% |
| 2026-12-26, trial `wide-1` | 49.3% |

New seeds, 4,000 games each (±1.5): the 2026-12-05 network beats the
2026-12-19 one 55.8% and `best.bpk` 62.0% on the held-out decks, and loses to
them on the owner's two decks (41.6% and 42.0%). With search it is level with
`search.bpk` on the held-out decks (48.9% ±3.5). So training since 2026-12-05
bought the owner's decks with general play. The gates did not show it: they
compare a candidate only with the network before it, on the training decks and
on new seeds each round.

**The network alone never fuses (2026-12-27)**: in 200 games with the
Polymerization theme deck (`data/built/owner_fusion_40.json`) `best.bpk` could
activate Polymerization in 43% and did so in 0%; The Flute of Summoning Dragon
2% and 0%. With search (`search.bpk`, 100 evaluations, 60 games) it could in
41% and did in 35%, the Flute 20% and 16%. Decks tuned by the network alone
therefore lose their combo cards; training decks need these combos.

**The 163-deck session (Kaggle, 2026-12-27, 11.3 hours, 113 rounds)**: 30
rounds of the 2026-12-19 network's own play, then 83 of its search games. On
the fixed games above (±2.2): round 10 53.2%, 20 52.9%, 30 51.6%, 60 51.6%,
75 48.0%, 90 49.2%, 105 40.9%, 114 48.2%; its `best.bpk` 52.0%. New seeds,
`best.bpk` of the session:

| Against | Held-out decks | The owner's two decks |
| --- | --- | --- |
| shipped `best.bpk`, alone | 55.5% ±1.5 | 40.5% ±1.5 |
| the 2026-12-05 network, alone | 43.5% ±1.5 | |
| `search.bpk`, with search | 47.4% ±3.5 | 42.5% ±4.8 |

Not shipped. Varied decks helped for the first 10 rounds; the search games then
made it worse: their candidates scored 43.6% on average against the best over
82 gates, 4 of them above 50%. The run crashed twice on engine bugs, both fixed
with a test: a sample had no monster to deal under Magical Hats, and Premature
Burial lost its monster when it went back to the Deck before its effect
resolved.

**Trials for the next session (2026-12-27, on the phone, 193 decks with the
theme decks)**: `best.bpk` taught by the 2026-12-05 network for one round of 500
games goes from 45.0% to 55.5% on the fixed games (±2.2) and still builds decks
that score 77%; against its teacher on new seeds 48.6% ±1.5 alone and 53.4%
±3.5 with search. Started from the 2026-12-05 network itself: 53.9%, its decks
62%. One round of the 2026-12-05 network's search games (400) made it weaker
alone (44.3% ±1.5 against itself before) and no better with search (50.9%
±2.8). The last session's search games were played by `search.bpk`, weak on
unknown decks. So the next one: 10 rounds taught by the 2026-12-05 network,
then its search games until 10 gates in a row keep the best.

**The next session (Kaggle, 2026-12-27, 4.8 hours, two GPUs, 193 decks)**: 10
rounds taught by the 2026-12-05 network, then 26 rounds of its search games,
stopped after 10 gates in a row kept the best. Fixed games (±2.2): round 3
56.6%, 10 53.9%, 16 55.9%, 24 57.1%, 28 56.2%, 36 53.9%; its `best.bpk` (round
26) 57.0%. The search rounds no longer spoil the network, but add nothing sure.
New seeds, that `best.bpk`:

| Against | Held-out decks | The owner's two decks | `data/built` |
| --- | --- | --- | --- |
| shipped `best.bpk`, alone | 62.9% ±1.5 | 46.0% ±2.2 | 61.4% ±2.2 |
| the 2026-12-05 network, alone | 49.8% ±1.5 | 52.8% ±2.2 | |
| `search.bpk`, with search | 43.1% ±2.4 | 37.1% ±3.3 | 51.8% ±3.6 |

`tools/ship_check.py` (seed 177000000) fails it: overall 47.9% ±3.6, Exodia
mirror 40.4% ±6.1; slot 3 mirror 58.4% ±6.1, held-out decks 59.8% ±1.5. It
picks better decks: six decks each, played by the shipped network against the
built decks and slot 3, 71.8% ±0.9 against 67.1% ±1.1. Alone it now fuses: with
the Polymerization deck it could in 126 of 300 games and did in 110 (shipped: 3
of 118). Two GPUs: about 4,000 samples/s in long epochs, 2,300 with one; in
short ones the second GPU's start costs more than it saves. A search round is
mostly CPU (50 of 540 s on the GPUs).

Shipped (owner's exception, 2026-12-28) as `best.bpk` and `builder.bpk`;
`search.bpk` stays. With it playing, the best deck stays too (seed 180000000: its
closest rival of the session's eight 50.5% ±1.5 head to head).
