# ADR-0002: How the deck builder searches, and where it lives

**Status:** Proposed (2026-12-10), for the owner to accept before M8 step 1
**Date:** 2026-12-10
**Deciders:** the owner
**Plan:** `docs/m8-plan.md` (approved 2026-12-07), steps 1 and 2

## Context

M8 builds, for each of the 12 styles, a deck that ranks above that style's
fixed deck in a league and beats it head to head on fresh seeds (95%
interval above 50%, 2,000 games). The shipped network judges every deck
(no co-evolution in M8). The plan fixes the outline: a lane per style, a
race among candidates, then a statistical test before a swap is kept.
Three questions are still open, and step 1's code depends on all three.

**1. The noise.** Measured 2026-12-06 to 12-10, the network on both sides,
4 threads:

- 40 to 56 games/s, so about 160,000 games an hour.
- One game's score (win 1, draw or deck-out win a half, loss 0) has a
  variance of at most 0.25. Two decks measured on separate games differ by
  ±3.1 points (95%) after 2,000 games each, and one swap in 40 cards moves
  a deck by a few points at most.
- `tools/deck_theme.py` judged swaps on 180 games and kept luck: in two of
  five themes the searched deck scored below its seed on fresh seeds.

**2. Shared seeds, measured (2026-12-10).** A game depends only on its
seed and the two deck lists. The engine numbers and shuffles the Main Deck
by slot (`Game::new`: a seeded permutation of slot positions, which
depends only on the deck's length). A candidate that puts its new card in
the old card's slot therefore deals every other card to the same place.
Each deck was played against a fixed opponent on the same 400 seeds, and
each candidate's games were compared with the base deck's, seed by seed:

| Base deck (vs opponent) | Swap | Candidate's slots | Games identical action for action | Correlation of results | Variance of the difference, share of unpaired |
| --- | --- | --- | --- | --- | --- |
| WATER (vs E3) | Great White → Flame Cerebrus | same slot | 190 / 400 | 0.80 | 0.20 |
| WATER (vs E3) | the same | new card last, others shift | 1 / 400 | 0.32 | 0.68 |
| E5 (vs Dragon) | Mirror Force → The Regulation of Tribe | same slot | 236 / 400 | 0.74 | 0.26 |
| E5 (vs Dragon) | the same | sorted by id (what `mutate` makes now) | 0 / 400 | 0.21 | 0.79 |

A slot-stable swap needs 4 to 5 times fewer games for the same precision
than today's sorted mutants. About half the games never meet the swapped
card and replay exactly: the network reads its own Deck, but here that
rarely changed a choice.

**3. The code to reuse, and its weight.**

- `ygo_train::league` holds `Arena` (plays deck A against deck B on given
  seeds), `Results` (totals by who went first), `score` and `mutate`. Only
  `ygo-cli` (`BotArena`) and `ygo-train`'s league test use them from
  outside.
- `Arena::play` returns totals, so no game can be matched to its seed.
  `sim::play_games` also returns games in worker order, not seed order.
- `ygo-train` pulls 188 crates (burn with autodiff and optimisers).
  `ygo-data` pulls 24 and `ygo-engine` 32. `crates/ygo-deckbuilder` is
  empty.

Constraints: KISS, no new dependency; nothing about limits, styles or rules
in code (owner); the engine does no I/O; every run reproducible from its
seed, and resumable across 2-hour jobs; tests run with the random bot.

## Decision

1. **Search:** per-style lanes. Each round, 16 candidates race by
   successive halving (192 games each, the best 4 play 576 more). The
   winner is kept only after a paired sequential test on fresh seeds: up
   to 2,000 seeds in 4 looks, kept when the Pocock-adjusted lower bound
   (2.361 for 4 looks at 5%) of the mean paired difference is above 0, and
   stopped early when the upper bound falls below 0.
2. **Common random numbers:** a candidate is its incumbent with cards
   replaced in place. The builder keeps a deck as its 40 slots in order
   (`Deck` entries listed slot by slot, which `DeckList::from` already
   expands in order). `mutate` gains a slot-stable form. Every comparison
   (race and test) plays the incumbent on the same seeds, opponents and
   seats.
3. **Per-game outcomes:** `Arena` gets `play_each`, which returns one
   outcome per game, in seed order: who went first, and the first deck's
   score in halves. `play` becomes a provided method that totals them, so
   the league's code does not change. `BotArena` sorts its games by seed.
4. **Placement:** `Arena`, `Results`, `score` and `mutate` move from
   `ygo_train::league` down into `ygo-deckbuilder`, which depends on
   `ygo-data` and `ygo-engine` only (no burn). `ygo-train` uses them from
   there. The style rules live in `data/styles.json`, loaded and validated
   by `ygo-data` like every data file. The CLI (`ygo build-deck`) plugs in
   `BotArena`.

## Options considered

### Search method

#### A. Lanes, a race, a paired sequential test (chosen)

| Dimension | Assessment |
| --- | --- |
| Complexity | Medium: the race, the test and the run state, about 500 lines with tests |
| Cost | About 9,400 games (3.5 minutes) a round at most; most confirmations stop at 500 or 1,000 seeds |
| Reliability | A kept swap is better at the 5% level on games the race never saw |
| Fit | Every style gets the same budget (M7's lesson) |

**Pros:** the race spends few games on the 15 likely losers. Only fresh
seeds decide, so the best of 16 is never kept for its lucky race games (the
winner's curse). Pairing makes each game count 4 to 5 times.
**Cons:** this is new code to write and test. A round with no clear winner
keeps nothing. If true gains per swap are below about 1.6 points, few
rounds keep anything (step 2 measures this; step 3 adds guided proposals
if fewer than 1 round in 10 keeps its winner).

#### B. The M7 league, run per style

| Dimension | Assessment |
| --- | --- |
| Complexity | Low: the league exists; add a per-lineage budget |
| Cost | 20 games a pair, cheap per agent |
| Reliability | Low: ratings ±55 at two deviations; ranks inside the noise (`docs/m7-plan.md`) |
| Fit | Selection is global; a quota keeps lineages alive but does not test a swap |

**Pros:** it needs almost no new code, and the gate itself is a league.
**Cons:** nothing tests that a mutant beats its parent. M7 showed best
mutants within two deviations of their fixed decks, which is exactly what
the stricter gate rejects.

#### C. Hill climbing, one candidate at a time, with the same sequential test

| Dimension | Assessment |
| --- | --- |
| Complexity | Low: the test alone, no race |
| Cost | Up to 4,000 games per candidate, mostly spent rejecting neutral swaps |
| Reliability | As A |
| Fit | As A |

**Pros:** it is the simplest correct search.
**Cons:** most single swaps are neutral or worse, so nearly the whole
budget goes to confirming rejections. A's race screens 16 candidates for
about the cost of one and a third full confirmations (5,376 games against
4,000).

#### D. The network's value head as the judge, no games

| Dimension | Assessment |
| --- | --- |
| Complexity | Low |
| Cost | Thousands of times cheaper |
| Reliability | Unknown: the value head was trained on positions, not decks; its error is 0.64 to 0.93 (squared, on −1..1) in run 2 |
| Fit | Cannot decide differences of a few points |

**Pros:** it is very fast.
**Cons:** nothing has validated it as a deck judge, and the gate is decided
by games anyway. It could be revisited as a pre-filter for proposals.

### Comparing on shared seeds

| Option | Variance of a comparison (measured above) | Cost |
| --- | --- | --- |
| Separate seeds | 1.00 (two independent samples) | none |
| Shared seeds, sorted decks (today's `mutate`) | 0.68 to 0.79 | none |
| Shared seeds, slot-stable candidates (chosen) | 0.20 to 0.26 | `mutate` keeps slots; decks carry slot order |

### Where the code lives

| Option | Builds and tests | Upkeep |
| --- | --- | --- |
| **Move down into `ygo-deckbuilder`** (chosen) | Builder tests compile ~35 crates, no burn | One move; `ygo-train` and the CLI change their imports |
| Builder as a module of `ygo-train` | Every builder test builds burn (188 crates) | No move, but `ygo-deckbuilder` stays an empty crate |
| `ygo-deckbuilder` depends on `ygo-train` | As above, through the dependency | No move; a search that never trains pulls the trainer |

## Trade-off analysis

The gate demands a measured win, so the search must produce swaps that are
real, not lucky. A is the only option that both tests each kept swap on
fresh games and gives every style the same budget. B is cheapest to write,
but it repeats M7's result, which the stricter gate rules out. C is as
sound as A but spends its budget confirming rejections.

Pairing is the cheapest gain available: it costs nothing but keeping slot
order, and it cuts the variance by 4 to 5 times. At 2,000 seeds and
the Pocock bound, the smallest difference it can confirm falls from about
3.5 points to 1.6 to 1.8, which is the size of a good swap. Without it, A's confirmations would rarely pass.

Moving the shared pieces down puts the search next to its data and keeps
its tests free of burn. The cost is one move of four items that only two
callers import.

## Consequences

- **Easier:**
  - Swaps are kept only on evidence, and the 5% risk per kept swap is
    stated in the report.
  - The builder's tests run fast with the random arena.
  - Per-game outcomes also serve later card play stats and any per-seed
    analysis.
- **Harder:**
  - A deck file in the middle of a run lists its cards slot by slot, with
    repeated ids, so it is harder to read. The final decks are written
    sorted. A sorted deck plays the same expected score, only on different
    games.
  - `Arena` changes for every implementer: `BotArena` and the test arenas.
  - About half the race games replay the incumbent's games exactly. That
    is wasted CPU, accepted for simplicity. Caching the incumbent's games
    per round is the first saving if time runs short.
- **To revisit:**
  - The correlation was measured on 2 decks, 1 swap each. Step 1 measures
    it across all 12 styles and for 3-swap candidates; if it falls below
    0.5, re-check the confirmation's size.
  - If step 2 keeps too few winners, step 3's guided proposals (card play
    stats) come in. Option D could become a pre-filter.
  - Sequential looks use Pocock's constant for exactly 4 equal looks. A
    different look schedule needs a new constant.

## Action items

1. [ ] Owner accepts or changes this ADR.
2. [ ] Step 1: move `Arena`, `Results`, `score` and `mutate` into
   `ygo-deckbuilder`; add `Arena::play_each`; make `mutate` slot-stable;
   sort `BotArena`'s games by seed.
3. [ ] Step 1: `data/styles.json` in `ygo-data`; the race, the paired
   sequential test and the run state, with tests (a known better deck kept,
   a known worse one refused, a resumed run equals a straight one).
4. [ ] Step 1: measure the slot-stable correlation for all 12 styles and
   for 3-swap candidates; record it in `docs/m8-plan.md`.
