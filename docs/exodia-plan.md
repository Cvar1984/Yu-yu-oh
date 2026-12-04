# Exodia plan: teach the network to play the owner's Exodia deck

Status (2026-12-04): approved by the owner; code done; training run under way.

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
