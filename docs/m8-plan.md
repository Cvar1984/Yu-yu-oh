# M8 plan: the deck builder

Status (2026-12-15): approved by the owner (answers below). Step 0 done:
nothing shipped (report below). ADR-0002 and `docs/m8-design.md` accepted
(2026-12-15). Step 1 done (2026-12-15, report below). Step 2 done with E1 Toon in place
of WATER (the owner asked for the strongest Toon deck; report below). Network v2
shipped first (`docs/network-v2-plan.md`), so the builder judges decks with
a network that knows each card it has played.

Owner's answers (2026-12-07):

- **12 styles:** the five themed decks, the six enemy decks and the Exodia
  deck.
- **A rule per style** in a data file (never in code): at least 15 theme
  monsters for a themed deck, locked signature cards for the others (the
  five Exodia pieces for Exodia).
- **No co-evolution in M8:** the shipped network judges every deck.
- **Run here** in resumable jobs, and a **stricter gate**: each built deck
  also beats its fixed deck on fresh seeds (95% interval above 50%, 2,000
  games).

Gate (owner, 2026-11-29, made stricter 2026-12-07): in a league, the
builder's best deck of each of the 12 styles ranks above that style's fixed
deck, and beats it head to head on fresh seeds (95% interval above 50%,
2,000 games).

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
  at most. Shared seeds narrow this (measured 2026-12-10,
  `docs/adr/0002-deck-builder-search.md`): a candidate that keeps every
  card's slot correlates 0.74 to 0.80 with its parent game by game, so a
  paired comparison has a fifth to a quarter of the variance.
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

The search method, the shared seeds and where the code lives are decided
in `docs/adr/0002-deck-builder-search.md` (proposed 2026-12-10). The
types, files, commands, seeds and failure handling are in
`docs/m8-design.md` (proposed 2026-12-10).

Each style is its own lane with its own budget, so no style starves. A lane
starts from its fixed deck (the incumbent) and runs rounds:

1. **Propose.** 16 candidates, each the incumbent with 1 to 3 swaps from
   the full pool under the ban list, deck rules and the style rule.
2. **Race (successive halving).** Each candidate plays the gauntlet (the
   12 shipped decks, each seat in half the games) on the same seeds: 192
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
minutes. Twenty rounds for 12 styles is about 14 hours here: one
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
   reaches 50%); otherwise keep the network and note it. With no
   co-evolution in M8 these 414 rows are never trained, so this matters
   more.
1. **Library** (`ygo-deckbuilder`, no burn; ADR-0002). Move `Arena`,
   `Results`, `score` and `mutate` from `ygo_train::league` into it; the
   league uses them from there. `Arena::play_each` gives one outcome per
   seed, and `mutate` keeps every card's slot. Add the style rule (`data/styles.json`, read by
   `ygo-data` like every data file), the race, the paired sequential test,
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
4. **The full run.** All 12 styles, 20 rounds each, in 2-hour resumable
   jobs.
5. **The gate.** A league as in M7 with the lineage quota, the built decks
   added as fixed members of their lineages, 50 generations, plus each
   built deck against its fixed deck on fresh seeds (2,000 games). Report
   in this file.

Each step ends with `scripts/check.sh`, a commit and a push; I report the
numbers before starting the next step.

## Step 2 report (2026-12-15): `ygo build-deck` and an E1 Toon run

The owner asked for the strongest Toon deck, so the first run is the E1
Toon lane instead of WATER: the shipped network on both sides, the default
settings (16 candidates, race 16 then 48 games per gauntlet deck, 4 looks of
42, z 2.361), seed 1, 4 threads, `build/toon.json`.

- **Time:** 20 rounds in 70 minutes, 134 to 247 s a round (mean 210 s),
  inside the design's 3.5 minutes.
- **Kept:** 4 of 20 (rounds 2, 15, 16, 17), above the 1 in 10 that would
  call for guided proposals (step 3). 14 rounds went to the last look: most
  race winners are within 2 points of the current deck. A race winner's
  score is the best of 16 noisy scores, so it overstates; the confirmation
  showed gains of −5 to +5 points.
- **The deck** (`data/built/e1_toon.json`, report `data/built/e1_toon.md`;
  removed 2026-12-18 with its style, after the game's limits put Mirror Force at 1):
  the 13 locked Toon cards stay; out went Solemn Judgment, Dust Tornado,
  Swords of Revealing Light, a Trap Hole and a Mystic Tomato; in came
  Milus Radiant, a 7 Colored Fish, a Blue-Winged Crown, a Mirror Force and
  a Giant Rat. A beater in the opening hand: 42.7% (from 23.7%).
- **Fresh seeds** (2,004 games against the 12 shipped decks, the fixed
  deck on the same seeds): **47.3% ±2.2 against 36.7% ±2.1, +10.6 ±2.3**;
  better against 11 decks, even against E6. **Head to head, 2,000 games:
  62.80% ±2.10**, above 50%: the owner's stricter gate holds for this
  style.
- Still to measure: the paired correlation for every style (this run gives
  E1 Toon's: the confirmation's intervals, ±1.7 to ±2.2 points over 2,016
  paired games, against about ±4 unpaired at 2,000 games a deck).

## Step 1 report (2026-12-15): the library

`ygo-deckbuilder` holds the search; `ygo-train`'s league uses its `Arena`,
`mutate` and `mix`. Commits: 1a (`Arena::play_each`, slot-keeping
`mutate`, games in game order whatever the threads), 1b
(`data/styles.json`, style-keeping `mutate`), 1c (`race`, `test`, `odds`),
1d (`build`). Along the way a proptest found an engine bug (Magical Hats on
a Snatch Stolen monster shuffled cards across players); fixed with a
rulings test.

- **Styles:** the 12 shipped decks each keep their own rule
  (`tests/real_data.rs`); a broken file fails with its `DataError`; every
  mutant keeps its style, and with every card locked no swap is made.
  A lock means at least the deck's current copies, so a mutant may add a
  second copy of a locked card and then swap out the first one's slot; the
  copies hold, the slot may move.
- **The test:** a 20-point gain over 504 paired games is kept, a 20-point
  loss refused, no gain waits and is refused at the last look; 2.361 is
  stricter than one 95% look (a gain 1.96 keeps stays undecided).
- **Odds,** exact, equal to a count of every hand on a 13-card deck (hands
  of 0 to 6); E4 Big Beatdown checked by hand: 0.694 for a beater, 0.257
  for two Tribute monsters. For the shipped decks: beater 0.000 (Exodia)
  to 0.949 (EARTH); no monster 0.013 to 0.065; two Tribute monsters 0.000
  to 0.257 (E4).
- **The run,** with a stand-in arena where each beater is worth 10 points
  and a game's luck depends only on its seed: in 8 rounds of E3 Removal
  at the real settings, 6 kept, each adding a beater, each kept at the
  first look; the 2 winners no better (difference 0) were refused at the
  last look. With no card worth anything, no round keeps. A run stopped
  after 3 rounds, saved and resumed equals a straight run of 6.
- **Still to measure,** in step 2 with the network: how much shared seeds
  narrow the paired difference for every style and for 3-swap candidates
  (ADR-0002 measured 2 pairings and 1-swap candidates: correlation 0.74 to
  0.80).

## Step 0 report (2026-12-07): untrained rows, nothing shipped

Which rows did training move? Adam moves only the rows a training game
held, so I compared the card tables of run 2's first and last generations
(`checkpoints/v2/run-2/gen-1.bpk` and `gen-6.bpk`): 123 of the 1,024 rows
differ. They are exactly row 0 (hidden), the 121 cards of the 12 shipped
decks and the Sheep Token (made by Scapegoat). The other 901 rows (the 414
other pool cards, and the 487 rows past the pool) hold their random start
values.

A copy of the shipped network with those 901 rows set to row 0's vector:

- **Shipped decks:** 200 games of E1 against WATER with seed 31337. The
  records match the shipped network's action for action (30,538 lines;
  only the header's bot label differs), as expected since none of their
  rows changed.
- **Decks with unplayed cards:** each shipped deck with 8 random swaps to
  cards no shipped deck holds (the Exodia pieces kept), all legal by
  `check-deck`. The copy against the shipped network alone, each deck's
  mirror, fresh seeds: 50.79% ±2.00 (2,400 games, seeds 9,990,000+), then
  50.56% ±1.63 (3,600 games, seeds 9,970,000+): **50.65% ±1.27 over 6,000
  games**, no difference either way.

The random rows do not measurably hurt play: the features carry an
unplayed card. Under the shipping rule a network ships only if it is
better, so `data/networks/best.bpk` stays. The two helper methods and the
example program that made the copy were removed again (no use left); the
numbers above are the record. For the deck builder this means a deck that
brings in unplayed cards is judged on their features, as the network
before the card table judged every card.

