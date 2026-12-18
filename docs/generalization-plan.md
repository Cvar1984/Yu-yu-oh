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
