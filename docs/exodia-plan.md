# Exodia plan: teach the network to play the owner's Exodia deck

Status (2026-12-04): approved by the owner; run done. The trained network plays
Exodia (481 Exodia wins in 2,750 games, from 1) but plays the other decks
worse than the shipped one, so it did not ship (report below).

## Why

The owner's Exodia deck (`data/decks/owner_exodia_40.json`, 2026-12-03)
won 14.6% of 2,750 games with the shipped network on both sides, 250
against each shipped deck, and assembled Exodia once. In 240 recorded
games (seed 51000 to 54059, against E1, E3, E5 and Dragon) the network:

- Normal Summoned or Set an Exodia card 593 times (2.5 a game), using it
  as a weak monster;
- discarded 166 to Graceful Charity and sent 89 to the Graveyard with
  Painful Choice; 10 more went to the hand limit;
- never held more than 4 of the 5 at once (0 to 4 pieces: 11, 122, 82,
  22 and 3 games).

The network had never seen an Exodia deck. With search (`network-search`,
100 iterations) the deck did better against E1 Toon (41.0% ±9.6 over 100
games, against 21.6%) but still won by Exodia once. Search alone does not
find Exodia wins, so self-play alone would get almost no signal that
keeping the pieces wins.

## Owner's answers (2026-12-04)

- A bootstrap rule for the first generations, then plain self-play.
- The run happens here: 6 generations on this container's 4 cores.
- The result replaces `data/networks/best.bpk` only if it passes the M6
  gate against the shipped network; otherwise it stays a checkpoint.

## What changed

- `ygo train --against <decks>`: games pair each training deck with each
  of these decks (each pair equally often, each side first in half)
  instead of mirror games. The gate uses the same pairs, and in a pair
  of two decks each network plays each deck.
- `ygo train --keep-pieces N`: in the first N generations the self-play
  search may not choose a move that sends one of its own Exodia cards (the
  cards tagged `ExodiaPiece` or `ExodiaHead`) from the hand or Deck
  anywhere but the hand, while another move remains. The check plays the
  move on a copy of the game (`selfplay::loses_exodia_card`), so it holds
  for every card script and names no card: a Summon or Set of a piece, a
  discard of one (hand limit, Graceful Charity), a Painful Choice pick all
  lose it; a Sangan or Witch search for one keeps it. Those moves get no
  visits, so the policy targets teach the network the same. The rule is
  used only to make training games; the gate and every bot play without it.
- Tests: `crates/ygo-train/tests/exodia_rule.rs` (each case above, and a
  self-play game under the rule never loses a piece while another move
  remains), `crates/ygo-cli/tests/neural.rs` (a generation with `--against`
  and `--keep-pieces`; the gate plays both sides of a pair).

## The run

```sh
target/release/ygo train data/decks/owner_exodia_40.json \
    --against <the other 11 shipped decks> \
    --keep-pieces 3 --generations 6 --games 500 \
    --out checkpoints/exodia --threads 4 --seed 41000
```

From the shipped network; the M6 recipe otherwise (100 search iterations,
visit shares, 3 generations of games, 2 epochs, learning rate 3e-4, a
2,000-game gate). Generations 1 to 3 under the rule, 4 to 6 without.
500 games a generation instead of 800 to fit about 4 hours here.

## Measuring

1. The Exodia deck with the trained best against each shipped deck, the
   same opponents and seeds as before (250 games each, seed 31000): win
   rate, Exodia wins, deck-out losses, before and after.
2. The M6 gate for shipping: the trained best alone against the shipped
   network alone on fresh seeds, every shipped deck (250 games a deck in
   mirror games, plus the Exodia pairings); it ships only if the 95%
   interval lies above 50%.

## Report (2026-12-04)

The run as above, 6 generations unattended in 3 hours 45 minutes (16 to 23
minutes of self-play a generation, 12 to 17 of training, 1 of gate). Each gate
is the candidate against the run's best, both alone, over 2,002 games of the
Exodia pairings; "Exodia wins" counts both sides' in those games.

| Generation | Rule | Self-play decisions | Value error after | Gate | Exodia wins in the gate |
| --- | --- | --- | --- | --- | --- |
| 1 | on | 113,520 | 0.826 | **55.3% ±2.2, promoted** | 158 |
| 2 | on | 92,419 | 0.822 | 49.1%, kept | 277 |
| 3 | on | 86,681 | 0.801 | 49.3%, kept | 250 |
| 4 | off | 91,033 | 0.822 | **52.4% ±2.2, promoted** | 315 |
| 5 | off | 74,783 | 0.762 | 44.3%, kept | 323 |
| 6 | off | 71,961 | 0.759 | 46.3%, kept | n/a |

The best is generation 4 (`checkpoints/exodia/best.bpk`, git-ignored), the
first one trained on games without the rule: it keeps the pieces by itself.

**The Exodia deck, before and after** (its network on both sides, 250 games
against each shipped deck, seed 31000, the same games as before):

| Opponent | Before (shipped) | After (generation 4) | Exodia wins after |
| --- | --- | --- | --- |
| E1 Toon | 21.6% | 30.8% ±5.7 | 49 |
| E2 Special Summon | 7.2% | 24.0% ±5.3 | 47 |
| E3 Removal | 18.4% | 32.4% ±5.8 | 53 |
| E4 Big Beatdown | 44.0% | 46.0% ±6.2 | 58 |
| E5 DARK Plasma | 4.4% | 12.0% ±4.0 | 27 |
| E6 Gate Guardian | 14.8% | 20.4% ±5.0 | 29 |
| DARK | 10.4% | 28.8% ±5.6 | 58 |
| Dragon | 16.8% | 29.6% ±5.7 | 51 |
| EARTH | 10.0% | 23.6% ±5.3 | 43 |
| Pyro | 7.6% | 20.8% ±5.0 | 47 |
| WATER | 5.2% | 10.4% ±3.8 | 19 |
| **All** | **14.6%** | **25.3% ±1.6** | **481** (before: 1) |

Losses by deck-out fell from 704 of 2,349 to 39 of 2,053.

**The shipping gate** (generation 4 alone against the shipped network alone,
fresh seeds): pooled over everything 52.66% ±1.29 (5,750 games), but that
comes from the Exodia pairings (56.47% ±1.85, 2,750 games; when it plays the
deck facing the Exodia deck it wins 50% to 94%, because the shipped network
plays Exodia badly). In mirror games of the eleven other decks it scores
**47.4% ±1.9** (2,750 games; E2 Special Summon 35.6%, DARK 42.8%, E4 44.8%;
Pyro 58.4% and EARTH 56.0% better); the Exodia mirror 68.8%. The owner's
rule was to ship only a network that also beats the shipped one on the other
decks, so `data/networks/best.bpk` stays. Training on Exodia pairings only
made the network forget some of the other decks' play.

Next, if the owner wants a shipped network that plays Exodia: train from
generation 4 on a mix of the Exodia pairings and every deck's mirror games
(the M6 decks), so neither is forgotten, gated over both; longer runs
belong on the owner's GPU machine.
