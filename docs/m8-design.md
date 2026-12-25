# M8 design: the deck builder

Status (2026-12-15): accepted by the owner, with ADR-0002 and the locked
cards in section 7. It fills in `docs/m8-plan.md` (approved 2026-12-07) and
`docs/adr/0002-deck-builder-search.md` (the search method, shared seeds and
where the code lives) down to types, files and commands. Step 1 builds
from it.

## 1. Requirements

**Functional**

- F1. For each of the 12 styles (the five themed decks, the six enemy
  decks, the Exodia deck), start from its fixed deck and search for a
  stronger deck that keeps the style's rule.
- F2. A round in a lane: propose 16 slot-stable candidates, race them, and
  confirm the winner against the lane's current deck with a paired
  sequential test on fresh seeds (ADR-0002).
- F3. Every candidate is legal: cards from the pool, the ban list, the deck
  rules from `rules.toml`, and the style rule.
- F4. Outputs per style: the built deck (`data/decks` format), a report
  (score against each gauntlet deck, first and second player, 95%
  intervals, next to the fixed deck on the same seeds) and opening-hand
  odds.
- F5. `ygo build-deck` runs it; a run stops and resumes between rounds.

**Non-functional**

- N1. Reproducible: the same state file, seed and settings give the same
  decks, whatever the thread count.
- N2. Resumable: one background job runs at most 2 hours here; a stopped
  job loses at most the round in progress.
- N3. Budget: 20 rounds for each of the 12 styles fits in about 14 hours on
  this container's 4 cores (45 games/s).
- N4. Fast tests: the builder's tests use the random bot and never build
  burn.
- N5. Data rules of the project: strict formats (`deny_unknown_fields`,
  `schema_version`), nothing about styles or limits in code, a changed file
  fails loudly.

**Constraints**

- Rust, the existing workspace, no new dependency.
- The engine does no I/O; the shipped network judges every deck (no
  co-evolution in M8, owner 2026-12-07).

## 2. High-level design

```
 data/styles.json ──┐   data/decks/*.json   config/rules.toml, cards, ban list
                    ▼          ▼                      ▼
              ┌──────────────────────────────────────────────┐
              │ ygo-data   Styles, Deck, Bundle, check_deck  │  (load + validate)
              └──────────────────────┬───────────────────────┘
                                     ▼
 ┌─────────────────────────────────────────────────────────────────────┐
 │ ygo-deckbuilder   (no burn: ygo-data + ygo-engine)                  │
 │                                                                     │
 │  arena.rs   Arena (play_each, play), Outcome, Results, score        │
 │  slots.rs   Slots (a deck by slot), mutate (slot-stable), the rule  │
 │  test.rs    the paired sequential test (Pocock bound)               │
 │  race.rs    successive halving over candidates                      │
 │  odds.rs    opening-hand odds                                       │
 │  build.rs   Build: lanes, rounds, the state file, the log           │
 └──────────────▲───────────────────────────────────▲──────────────────┘
                │ Arena, mutate                     │ Build, Arena
 ┌──────────────┴──────────┐          ┌─────────────┴────────────────────┐
 │ ygo-train   league      │          │ ygo-cli  `ygo build-deck`        │
 │ (imports moved items)   │          │  BotArena ─► sim::play_games ─►  │
 └─────────────────────────┘          │  ygo-play bots ─► the network    │
                                      └──────────────────────────────────┘
```

Each crate keeps one job. `ygo-deckbuilder` decides which games to play and
what they mean; it never plays a game itself. `ygo-cli` turns an `Arena`
call into games with the shipped network (`BotArena`, already used by the
league). Tests plug in a random arena.

### A round, step by step

```
lane (style s, current deck D, round r)
 1. propose:  16 × mutate(D, rule_s, 1..=3 swaps)      ─ in-place slots, legal
 2. race 1:   each candidate × 12 gauntlet decks × 16 games, seeds R(s, r, 1)
              rank by mean score, keep the best 4
 3. race 2:   the 4 × 12 decks × 48 more games, seeds R(s, r, 2); keep the best
 4. confirm:  winner W and D, 12 decks × 42 games a look, fresh seeds C(s, r, k)
              d_i = score(W, i) − score(D, i) per (deck, seed, seat)
              look k = 1..4: keep if lower bound > 0, refuse if upper bound < 0
 5. if kept:  D ← W   (log the swaps and the numbers either way)
 6. save the state file (atomic), append one line to the log
```

Every candidate in a race plays the same seeds, opponents and seats, so
their ranking compares like with like. The confirmation plays W and D on
seeds no race saw. Lanes take turns round by round (lane 1 round 1, lane 2
round 1, ...), so a stopped run leaves every style equally far along.

## 3. Deep dive

### 3.1 Data model

**`data/styles.json`** (new, `schema_version` 1, read by `ygo-data`):

```json
{
  "schema_version": 1,
  "note": "What keeps each style while the deck builder swaps cards (owner, 2026-12-07).",
  "styles": [
    { "name": "WATER", "deck": "owner_water_40.json",
      "theme": { "attribute": "WATER", "min_monsters": 15 } },
    { "name": "Pyro", "deck": "owner_pyro_40.json",
      "theme": { "race": "Pyro", "min_monsters": 15 } },
    { "name": "E1 Toon", "deck": "enemy_e1_toon.json",
      "locked": [ { "id": 15259703, "name": "Toon World", "count": 1 } ] },
    { "name": "Exodia", "deck": "owner_exodia_40.json",
      "locked": [ { "id": 33396948, "name": "Exodia the Forbidden One", "count": 1 } ] }
  ]
}
```

(An example from 2026-12-07: since 2026-12-18 only the Exodia style is left,
the other decks having broken the game's limits.)

- `deck` names a file in `data/decks/`; the style's lane starts from it,
  and it is that style's fixed deck in the gate.
- `theme` (optional): exactly one of `attribute` or `race`, and the least
  number of Main Deck monsters with it.
- `locked` (optional): cards the deck always keeps, at least `count`
  copies each. `name` is for humans and never checked.
- Loading fails (`DataError`) on an unknown field, an unknown card id, a
  missing deck file, a `theme` with both or neither of `attribute` and
  `race`, or a fixed deck that breaks its own style's rule. The fixed
  themed decks hold 18 to 21 theme monsters today (checked 2026-12-10), so
  15 holds.

**The run state** (`build/<name>.json`, git-ignored like `league/`):

```
Build {
  schema_version: 1,
  seed: u64,
  settings: Settings { candidates: 16, max_swaps: 3, race: [16, 48],
                       finalists: 4, look_games: 42, looks: 4, z: 2.361 },
  gauntlet: [Deck],              // the decks themselves, in order
  lanes: [Lane {
    style: Style,                // the style's rule, as loaded
    deck: Deck,                  // the current deck, entries in slot order
    rounds: [Round {
      candidates: usize,         // proposed; fewer than 2 skips the round
      swaps: [{ slot, out, in }],  // the race winner's swaps
      race: [f64],               // the finalists' scores, best first
      looks: [{ n, mean, low, high }],
      kept: bool,
    }],
  }],
}
```

The state holds decks and results only, never games, so it stays small
(about 100 KB after 240 rounds). The gauntlet decks and each style's rule
are stored whole, not by file name, so a resumed run cannot pick up an
edited file; a round holds no wall-clock time, so a resumed state equals a
straight one (the CLI's log reports times). The run's settings are stored in the
state, so a resumed run cannot silently change them: a flag that differs
from the stored value is refused.

**Outputs** (`--out <dir>`), per style: `<style>.json`, the built deck,
sorted by id and labelled `for: "owner"` with the run's numbers in
`notes`; and `<style>.md`, the report with the odds. A Markdown log beside
the state gets one line per round, as the league's does.

### 3.2 Interfaces (Rust)

```rust
// arena.rs: moved from ygo_train::league, extended (ADR-0002).
pub type Results = [[u32; 3]; 2];            // unchanged
pub struct Outcome { pub a_first: bool, pub halves: u8 } // a's score: 0, 1 or 2 halves
pub trait Arena {
    /// One outcome per game, game i on seed `seed + i`, `a` first in even games.
    fn play_each(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Vec<Outcome>, String>;
    fn play(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Results, String> {
        self.play_each(a, b, games, seed).map(|o| tally(&o))
    }
}
pub fn score(r: &Results) -> f64;            // unchanged

// slots.rs
pub struct Slots(Vec<CardId>);               // the Main Deck by slot; Extra Deck unchanged
pub fn mutate(deck: &Deck, rule: &Style, bundle: &Bundle, swaps: usize,
              rng: &mut ChaCha8Rng) -> Option<Deck>;  // in-place; None if no legal result
pub fn keeps(deck: &Deck, rule: &Style, bundle: &Bundle) -> bool;

// test.rs
pub enum Verdict { Keep, Refuse, Undecided }
pub struct Look { pub n: usize, pub mean: f64, pub low: f64, pub high: f64 }
pub fn look(diffs: &[f64], z: f64) -> Look;
pub fn verdict(look: &Look, last: bool) -> Verdict; // Undecided at the last look → Refuse

// odds.rs
pub struct Odds { pub beater: f64, pub no_monster: f64, pub two_tributes: f64 }
pub fn opening_odds(deck: &Deck, shared: &Shared, hand: usize) -> Odds; // exact, by counting

// build.rs
pub struct Build { /* the state above */ }
impl Build {
    pub fn new(lanes: Vec<(Style, Deck)>, gauntlet: Vec<Deck>, settings: Settings, seed: u64) -> Result<Self, String>;
    pub fn next_lane(&self, among: &[usize]) -> Option<usize>;   // fewest rounds, first on a tie
    pub fn run_round(&mut self, lane: usize, arena: &dyn Arena, bundle: &Bundle) -> Result<&Round, String>;
    pub fn load(path: &Path) -> Result<Self, String>;
    pub fn save(&self, path: &Path) -> Result<(), String>;   // temp file, then rename
}
```

`mutate` keeps the league's behaviour (half the time another copy of a card
already in the deck, else any Main Deck card of the pool), but it writes
the new card into the old card's slot. The league calls it with a rule
that allows everything, so its results change only in slot order. Its
tests are updated for that, and its resumed-equals-straight test still
holds.

### 3.3 CLI

```
ygo build-deck --state build/m8.json [--styles data/styles.json] [--style <name>]...
               [--rounds N] [--max-minutes M] [--seed S] [--threads 4] [--out <dir>]
ygo build-deck --state build/m8.json --report --out <dir>
```

- A new state is created from `--styles`, the gauntlet (every deck in
  `data/decks/`) and `--seed`. An existing one resumes.
- `--rounds N` runs until every chosen lane has N rounds. `--max-minutes`
  stops between rounds once that time has passed (110 here, inside the
  2-hour job limit).
- `--report` writes the outputs from the current decks: the decks, the
  reports (2,000 fresh games per style against the gauntlet, the fixed
  deck on the same seeds) and the odds.

### 3.4 Seeds

All seeds come from the run seed through SplitMix64 (the league's `mix`),
applied to the run seed combined with (lane, round, stage). Race stages and
confirmation looks are separate stages, so a confirmation never reuses a
race seed.
Opponent j of a stage gets the stage seed plus `j × 10⁶`, so the games of
one stage never overlap. The same seeds go to every candidate (race) and
to both decks (confirmation). Fresh seeds for the final report and the gate
come from a separate seed range, as `tools/ship_check.py` does.

### 3.5 Opening-hand odds

These come from exact counting (hypergeometric), not sampling. The hand is
`hand.opening_size` from `rules.toml` (5). A card counts as a beater when
it is a Main Deck monster with ATK 1,600 or more that the engine lets you
Normal Summon (`CardStats::can_normal_summon` with its script, so
`Tag::CannotNormalSummon` counts) at Level 4 or lower. Tribute monsters
are Level 5 or higher. Every rule comes from card data and scripts, so
there is no hand-made list.

### 3.6 Failures and retries

| Failure | Handling |
| --- | --- |
| A bad `styles.json`, deck or rules file | `DataError` at start, before any game |
| `mutate` finds no legal candidate (a tight style rule) | up to 50 tries a swap, as today; a round with fewer than 2 candidates is logged and skipped |
| A game errors (an engine or bot error) | the round fails; the state is not saved; the error names the decks and seed; a rerun repeats the round exactly |
| The job is killed mid-round | the state file is the last complete round (atomic write); resuming repeats that round |
| A state file from another version | refused with both versions named, as the league does |

There are no retries inside a round: games are deterministic, so a retry
would only repeat the failure.

## 4. Scale and reliability

**Load per round** (at most; the confirmation usually stops early):

| Stage | Games |
| --- | --- |
| Race 1: 16 candidates × 12 decks × 16 | 3,072 |
| Race 2: 4 finalists × 12 decks × 48 | 2,304 |
| Confirm: 2 decks × 4 looks × 12 decks × 42 | ≤ 4,032 |
| **Round** | **≤ 9,408, ≤ 3.5 minutes** |

12 lanes × 20 rounds = 240 rounds: at most 2.26 million games, about 14
hours, or 8 jobs of 110 minutes. Early stops should cut a third to a half
of the confirmation games (step 2 measures this).

**Parallelism:** games run on 4 threads inside one `play_each` call; lanes
and stages run one after another. More threads speed up every stage alike,
and results never depend on the thread count (games are sorted by seed,
each game seeded on its own).

**Observability:** the Markdown log has one line per round: lane, round,
swaps, race scores, each look's bounds, kept or refused, seconds. The CLI
prints the same line, so a background job can be followed with `tail`.

## 5. Tests (step 1)

With the random arena, no burn:

- Every proposed candidate passes `check_deck` and its style rule; locked
  cards and the theme minimum are never broken; only the swapped slots
  change.
- `play_each` in seed order: totals equal `play`; the same seeds give the
  same outcomes at 1 and 4 threads (in `ygo-cli`, with the random bot).
- The test: synthetic differences with a known mean above 0 are kept,
  below 0 refused, 0 refused at the last look; the Pocock bound is used.
- The race returns the best candidate when one is clearly better (a fake
  arena with fixed scores).
- Odds equal a brute-force count on a small deck.
- A run stopped after round k and resumed equals a straight run (states
  equal).
- `styles.json`: the shipped file loads; each broken case fails with its
  `DataError`.
- The league's tests still pass with the moved `Arena` and `mutate`.

## 6. Trade-offs

| Decision | Gained | Given up |
| --- | --- | --- |
| Lanes round-robin, sequential | A stopped run is fair to every style; simple | No lane runs ahead when one improves fast |
| Fixed race sizes (16, 48 games per deck) | Simple, the same cost every round | An adaptive race could stop early on clear losers |
| Exact odds by counting | No noise, no seed | Only odds that card data and scripts can express |
| The state holds decks and numbers, not games | Small file, quick resume | A rerun replays the round's games |
| A slot-ordered deck inside the run | 4 to 5 times less noise (ADR-0002) | Run decks are harder to read; outputs are re-sorted |
| The gauntlet is the 12 shipped decks | Fixed and reproducible; matches the gate's styles | The league's best mutants are not in it; the gate's league checks against them |

**To revisit as it grows:**

- Caching the current deck's confirmation games, if time runs short.
- Card play stats and guided proposals (plan step 3), if fewer than 1
  round in 10 keeps its winner.
- A gauntlet that includes the league's best mutants, if built decks rank
  above their fixed decks but below the league's best.
- If co-evolution comes back after M8: the round loop stays; a training
  stage would join between rounds.

## 7. The owner's answers (2026-12-15)

1. ADR-0002 and this design are accepted.
2. The locked cards per style without a theme, as proposed (the cards
   each deck was built around), each keeping **the deck's current
   copies**:

   | Style | Locked |
   | --- | --- |
   | E1 Toon | Toon World, Toon Mermaid, Toon Summoned Skull, Blue-Eyes Toon Dragon, Manga Ryu-Ran |
   | E2 Special Summon | Black Luster Ritual, Black Luster Soldier, Black Illusion Ritual, Relinquished, Turtle Oath, Crab Turtle |
   | E3 Removal | Fissure, Tribute to the Doomed, Nobleman of Crossout, Raigeki Break |
   | E4 Big Beatdown | Blue-Eyes White Dragon, Red-Eyes Black Dragon, Summoned Skull, Axe of Despair, Megamorph |
   | E5 DARK Plasma | Mystic Plasma Zone, and at least 15 DARK monsters |
   | E6 Gate Guardian | Gate Guardian, Sanga of the Thunder, Kazejin, Suijin |
   | Exodia | the five pieces |

   The five themed decks keep at least 15 monsters of their Attribute or
   Type (owner, 2026-12-07).
