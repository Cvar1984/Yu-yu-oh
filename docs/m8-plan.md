# M8 plan: the deck builder

Status (2026-12-06): draft, waiting for the owner's answers (end of this
file). Nothing is built until they are answered. Network v2 shipped first
(`docs/network-v2-plan.md`), so the builder judges decks with a network
that knows each card it has played.

Gate (owner, 2026-11-29; `docs/handoff.md`): in a league, the builder's
best deck of each style ranks above that style's fixed deck. The styles are
the five themed decks and the six enemy decks.

## What we know before starting

Measured or read on 2026-12-06:

- **Speed.** With the shipped network on both sides and 4 threads: 40 games/s
  (WATER against E3, 400 games) and 56 games/s (E5 against Dragon). Plan
  with 45 games/s, about 160,000 games an hour.
- **Noise.** One game's score (win 1, draw or deck-out win a half, loss 0)
  has a variance of at most 0.25. A deck's score over n games has a 95%
  interval of ±1.96·√(0.25/n): ±7.1 points at 192 games, ±2.2 at 2,000.
  Comparing two decks measured separately doubles the variance, so 2,000
  games each give ±3.1. One swap in 40 cards moves the score by a few points
  at most. Step 1 measures how much playing both decks on the same seeds
  narrows this.
- **Earlier searches kept luck.** `tools/deck_theme.py` judged each swap on
  180 games. In two of five themes the searched deck scored below its seed
  deck on fresh seeds (handoff, 2026-11-28).
- **Global selection starves styles.** In M7's league with a lineage quota,
  weak styles got most new mutants (Toon 48, Dragon 36) and strong styles
  5 to 8. Most rating gaps were inside two deviations (±55), and 20
  head-to-head games say little (`docs/m7-plan.md`).
- **The network knows only 121 cards.** The 12 shipped decks hold 121
  distinct cards of the 535. Network v2's card table learned a row only for
  cards that were played: self-play and imitation used the shipped decks,
  and Adam (no weight decay) never moves an unused row. The other 414 rows
  still hold their random start values (Normal, std 0.1). A deck search that
  brings in those cards judges them with a network that treats each as a
  card with a random identity. Step 0 deals with this.
- **The code to reuse.** `ygo_train::league` has `Arena` (plays deck A
  against deck B on given seeds), `Results`, `score`, and `mutate` (legal
  swaps from the full pool under the ban list). `ygo-cli` has `BotArena`
  (the network on both sides) and the deck check. `crates/ygo-deckbuilder`
  is empty.

## Design

Each style is its own lane with its own budget, so no style starves. A lane
starts from its fixed deck (the incumbent) and runs rounds:

1. **Propose.** 16 candidates, each the incumbent with 1 to 3 swaps from
   the full pool under the ban list, deck rules and the style rule (question
   2).
2. **Race (successive halving).** Each candidate plays the gauntlet (the
   shipped decks, each seat in half the games) on the same seeds: 192
   games. The best 4 play 576 more. This picks a likely winner cheaply, but
   its score is inflated by being the best of 16 (the winner's curse), so it
   is never kept on these games.
3. **Confirm on fresh seeds.** The winner and the incumbent play the same
   new seeds (same opponent, same seat, same seed), up to 2,000 games in 4
   looks of 500. Score each seed as the winner's result minus the
   incumbent's. The winner replaces the incumbent only if the 95% lower
   bound of the mean difference is above 0. Looking 4 times needs a
   stricter bound: the Pocock constant for 4 looks at 5% is 2.361, used in
   place of 1.96. The test stops early when the upper bound falls below 0
   (clearly worse), which is what most candidates do.

A round costs about 3,072 + 2,304 + up to 4,000 = 9,400 games, about 3.5
minutes. Twenty rounds for 11 styles is about 13 hours here: one
background job runs at most 2 hours, so the builder saves its state after
every round and resumes from it. A test checks that a resumed run equals a
straight run (as `tests/league.rs` does for the league).

At the end each lane's incumbent is that style's built deck. For each built
deck the builder writes:

- the deck JSON in the `data/decks` format (`for: "owner"`, its name and the
  run's numbers in `notes`);
- a report: score against each gauntlet deck, first and second player
  separately, with 95% intervals on fresh seeds, next to the fixed deck's
  numbers on the same seeds;
- opening-hand odds (handoff: report consistency next to win rates),
  computed from card stats and script tags only, with no hand-made card
  lists: the chance of at least one Normal-Summonable monster with 1,600 or
  more ATK in the opening hand (`opening_size` from `rules.toml`, 5 now),
  of no monster at all, and of two or more monsters that need Tributes;
- card play stats from the confirmation games: for each card, how often it
  left the Deck, and the deck's score in games where it did against games
  where it did not. This shows weak cards in a deck. Guided proposals use it
  only if step 2's baseline needs them (step 3).

## Steps

0. **Untrained card rows.** Give the 414 unplayed cards' rows the hidden
   card's row (row 0): the network then treats a card it has never played
   as a card known only by its features, as before the card table. Check:
   games between shipped decks give the same results to the bit (their
   rows do not change). Then measure the old and new network alone against
   each other on decks that hold unplayed cards (league mutants, 2,000
   games). Ship only if the result is not clearly worse (its interval
   reaches 50%); otherwise keep the network and note it.
1. **Library** (`ygo-deckbuilder`, no burn). Move `Arena`, `Results`,
   `score` and `mutate` from `ygo_train::league` into it; the league uses
   them from there. Add the style rule, the race, the paired sequential test,
   the opening-hand odds and the run state with resume. Tests with a random
   arena: legality of every candidate, the style rule holds, the test keeps
   a known better deck and refuses a known worse one, a resumed run equals a
   straight one. Also measure, on real games, how much shared seeds narrow
   the paired difference.
2. **CLI and a first run.** `ygo build-deck --style <name|all> --rounds N
   --state <file> --out <dir>`, with `BotArena`. One lane (WATER, the
   deck_theme seed) for 5 rounds: check the numbers, the time per round and
   how often a winner is kept.
3. **Guided proposals, only if needed.** If fewer than 1 round in 10 keeps
   its winner, swap out the cards with the weakest card play stats and
   compare with random proposals on the same budget. Keep the better one.
4. **The full run.** Every style, the rounds the budget allows (question 4).
5. **Co-evolution** (question 3).
6. **The gate.** A league as in M7 with the lineage quota, the built decks
   added as fixed members of their lineages, 50 generations, plus each
   built deck against its fixed deck on fresh seeds. Report in this file.

Each step ends with `scripts/check.sh`, a commit and a push; I report the
numbers before starting the next step.

## Questions for the owner

1. **Styles.** The gate names 11 styles (five themed decks, six enemy
   decks). Your Exodia deck (2026-12-03) came after it. Does the builder
   also search an Exodia style? (My suggestion: no. Exodia stays a
   gauntlet opponent and a league member; its swaps are about a fixed set
   of pieces, which this search does not help with.)
2. **What keeps a style.** (a) Lineage only, as in the league: a Toon deck
   may drift away from Toons. (b) A small rule per style in a data file,
   never in code: at least 15 theme monsters for the themed decks (the
   deck_theme rule), and a few locked signature cards for each enemy style
   (for example Toon World for E1, the three Gate Guardian pieces for E6).
   (My suggestion: b, so "the best deck of each style" still plays that
   style.)
3. **Co-evolution** (handoff: score a deck with a policy trained on it). (a)
   None in M8: the shipped network judges every deck. (b) Once: after the
   search, self-play on the built and shipped decks (`ygo train --against
   --keep-training`), shipped only under the shipping rule, then the
   rankings are checked again. (c) Alternate search and training rounds.
   (My suggestion: b; c costs many times more.)
4. **Budget and the gate's margin.** About 3.5 minutes a round: 20 rounds
   for all 11 styles is about 13 hours here, run in 2-hour resumable jobs.
   Is that acceptable, or should the long run go to your machine? And
   M7's lesson says "ranks above" alone can be luck. Should the gate also
   require the built deck to beat its fixed deck on fresh seeds (95%
   interval above 50%, 2,000 games)? (My suggestion: yes.)
