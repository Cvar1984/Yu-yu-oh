# One model that plays and builds the deck

Owner (2026-12-24): one model that both plays and builds the best deck for
them, and M7 (the league) is skipped for it. "Best" is measured as before:
against the six enemy decks, a deck-out win counted as a draw, and decks
that lock themselves rejected.

Owner (2026-12-24, later the same day): there is no save game any more,
every card is complete. So a deck may use every card, up to the ban list's
limit; a collection file is an option (`--collection`), not the default.

| Step | State |
| --- | --- |
| 1. The network sees what cards do (inputs from the card text) | done |
| 2. Today's network takes the new inputs at weight zero, then trains | done |
| 3. Deck building as decisions of the same network: one card at a time from every card, within the ban list, with a forecast of how the deck will do | done |
| 4. Both trained together, some games on fixed decks | done: 59 rounds on Kaggle (below) |
| 5. Gate: its deck beats `save_a_tuned_40` on fresh games, and it plays at least as well as `data/networks/best.bpk` | playing passed under the merged rules, 2026-12-26 (last section); `save_a_tuned_40` is gone, its deck beats the earlier picker's |

## Step 1: inputs from the card text (2026-12-24)

Before, the network knew a Spell or Trap by its kind, subtype and how its
script starts, not by what it does. Of the 509 Main Deck cards 162 shared
their look with another card, 152 of them Spells and Traps: Pot of Greed,
Raigeki, Dark Hole and Heavy Storm were one card. A model like that cannot
choose a deck.

`ygo_ai::meaning` reads the modern card text into fixed numbers: what is
done, to whose cards and how many (draw, search, destroy a monster, take
control, ...), damage, Life Points, ATK, DEF and Level sizes and limits,
when it starts, what it works on, the Types and Attributes it names. The
encoder adds the cards the text names (`CardStats::names`). The card's
name and id still never reach the network. `CardStats` carries the text;
each text is read once per thread.

It looks for phrases, it does not know the rules: some cards read roughly
(Solemn Judgment's "half" is a flag and a stand-in amount). The script and
the engine decide what a card does; this is only what the network is told.
A new wording may need a new phrase in `meaning.rs`. The look-alike test
fails if two non-Normal cards of the pool come out the same, and
`tests/meaning.rs` pins what well-known cards read as.

Only some Normal Monsters still share a look: same Type, Attribute, Level,
ATK and DEF, so the same card in play. The four Exodia limbs are among
them; a deck builder must know they are different cards, which step 3 has to
handle.

## Step 2: old networks

`Net::from_bytes` also accepts files saved before these inputs: it adds
them at weight zero, so the network plays as it did. Saved again, the file
has the new size. Changing the number of text inputs later needs the same
care, because a file trained with them no longer fits.

Checked with the shipped network (2026-12-24, old and new program, same
seeds): 1,200 games of the network against itself, 200 against each enemy
deck, and 12 games of the network-guided search gave the same records, move
for move. The wider input costs speed: 46 to 47 games/s against 64 to 70
for the network alone (4 threads, the owner's phone), and the search took
16.6 s against 13.1 s.

## Step 3: the deck builder (2026-12-24)

A pick is a decision of the network like any other (`encode::encode_pick`):
the cards picked so far are its own Deck, each card that may come next is
an action, and the value is the forecast of the finished deck's score. No
phase, decision or action kind is set, which never happens in a game, so
the network can tell building from playing. The network has no new layer or
input. Each action also holds the copies already picked, which tells the
Exodia limbs apart.

- `ygo_deckbuilder::pool` decides what may come next: copies owned, the ban
  list, 40 cards (`main_min`), and no Gravity Bind or Messenger of Peace
  that would stop more than half of the deck's own monsters (owner,
  2026-11-22). A lock that is not one of those two cards is not caught.
  Fusion Monsters are not picked: with Polymerization in the deck, those
  whose materials are in it come along.
- `score` plays the deck against others, the network on both sides; a
  deck-out counts as a draw, whoever's.
- `ygo_train::building` turns scored decks into samples for
  `imitation::train_on`: every deck trains the forecast, a good one also
  the picks, the target being all cards still missing. `propose` makes the
  next decks to score by letting the network finish part of a good one.
- `ygo build-deck --out <file>` builds several decks from a collection,
  measures them against the six enemy decks, measures the best again on
  new games and saves it, with the odds of its opening hands.

The shipped network has never learned to pick, so `ygo build-deck` with it
gives poor decks until step 4 is done. Training on decks alone would also
change how the network plays: step 4 has to mix games and decks.

### Trial (2026-12-24, 27 minutes on the owner's phone)

A copy of the shipped network learned to build from save A; the shipped
network played every scoring game. It started from the five other save A
decks, then ran 7 rounds of 20 proposed decks (120 games each), training on
all decks so far and teaching the picks of the best 8.

| Against the six enemy decks | Score |
| --- | --- |
| Six decks built from nothing, before training | 2.0% ±0.8 |
| Six decks built from nothing, after | 35.6% ±2.9 |
| Its own first choice, after (1,200 games) | 49.4% |
| Proposed decks, first round to last | 24.3% to 50.6% |
| `save_a_tuned_40` (2,400 new games) | 60.1% ±2.0 |
| The best two decks found (2,400 new games each) | 61.9% and 62.7% ±1.9 |

So the picks can be learned. The two best decks are variants of the tuned
deck and not clearly better than it. The forecast is not useful yet: off by
8 to 12 points, and its correlation with the score of new decks swung
between -0.15 and 0.41 after the first round.

Two lessons for step 4:

- **Score decks with a fixed player.** With the trial network playing both
  sides its own deck scored 62.3% ±5.5, with the shipped network 49.4%.
  `ygo build-deck` uses one network for both, so compare decks only when
  the same network played.
- **Keep games in the mix.** After training on decks alone the network
  scored 47.0% ±4.9 against the shipped one on the tuned deck: no clear
  loss yet, but nothing protects its play.

## Step 4: playing and building together

`ygo train <decks> --build 20` runs the self-play generations of M6 with
building added (`crates/ygo-cli/src/train.rs`). A generation:

1. **Games.** The network's search plays itself: half mirror games on the
   given decks as before, half a good built deck against an enemy deck.
2. **Decks.** It proposes 20 decks, most by finishing part of a good one.
   Each plays 20 games against each of the six enemy decks; the best 8 of
   all decks so far play as many again, because the best of many is partly
   luck.
3. **Training.** A candidate learns from the games and all scored decks in
   one pass. Deck picks have batches of their own: one lists some 500 cards.
4. **Gate.** Playing: the candidate against the best player, 2,000 games
   (M6). Building: both networks build 8 decks from nothing, compared deck
   by deck. The candidate is adopted when its 95% interval is above the
   other's at one job and not below it at the other.

One fixed player scores every deck and stands at the playing gate: the last
network that won that gate (`player.bpk`). So decks stay comparable, and a
network adopted for its building cannot lose playing strength little by
little. When a better player comes, the good decks are scored again.

The run's folder holds `best.bpk` (the model), `player.bpk`, every
`gen-<g>.bpk` and the good decks, `deck-1.json` the best. `--resume` goes on
from it; the self-play games themselves are not kept.

Checked with the shipped network (2026-12-25): one small generation (32
self-play games, 4 new decks, 400 gate games) ran through in 5 minutes on
the owner's phone and turned the candidate down (playing 48.8% ±4.9,
building -0.1 ±1.2 points), as it should after so little training. Measured
there, per generation of the default size (800 games, 100 search
iterations): self-play about 55 minutes, training about 40, decks and gates
about 10. Self-play runs on the CPU, so many cores help it most; a GPU
speeds up the training only. On the phone a run should be smaller:

```sh
target/release/ygo train data/decks/enemy_*.json data/decks/save_a_tuned_40.json \
    --out checkpoints/joint --build 20 --games 200 --generations 10 --threads 7
```

## Speed (2026-12-25)

The first round on Colab (Tesla T4, 2 CPU cores; 200 self-play games, 20
new decks) took 2,361 s: self-play 1,694 s, scoring the new decks 166 s,
learning 28 s and then 9 s per epoch of 19,023 samples. The GPU was idle
for nearly all of it: over 90% of a search step was the network on the CPU,
which worked out some 59 cards again for every position, though nearly all
were the same as in the one before.

`ygo_ai::neural::Judge` keeps those results and skips zeros. Measured on one
core of the owner's phone, per position: network 512 to 43 µs, a whole
search step to 90 µs (network 43, encoding 22, the rest rules and tree).
With 7 threads and the same seeds, `ygo sim` went from 26 to 204 games/s for
the network and from 43.8 to 7.3 s for 7 games of the search. Over 94,460
scores the two differ by at most 0.00001. In 35 of 200 games they part ways,
each time between moves the network scores exactly equal.

Sending self-play positions to the GPU in batches could now save at most the
network's half of a step, less the cost of batching: not worth its
complexity on 2 cores.

## First long run (Kaggle, 2026-12-25)

Kaggle's T4 (4 CPU cores), 400 self-play games and 20 new decks per round:
59 rounds in 6 hours, 365 s per round, about 240 s of it self-play. The
build took 11.5 minutes. The run started from the shipped network.

| Rounds | Decks the best network builds from nothing | New decks | Best deck |
| --- | --- | --- | --- |
| 1-10 | 28.0% | 41.7% | 66.2% |
| 11-20 | 60.4% | 67.5% | 79.2% |
| 21-30 | 67.7% | 71.0% | 83.4% |
| 31-40 | 68.2% | 72.0% | 83.8% |
| 41-50 | 67.0% | 72.9% | 82.3% |
| 51-59 | 67.7% | 74.8% | 84.9% |

(Means over the rounds, against the six enemy decks.) Building was learned
in some 20 rounds and then held level; ten candidates were adopted, eight of
them by round 15.

Round 60 crashed: two Relinquished were equipped to each other and sent each
other to the Graveyard without end. An absorbed monster could still use its
own effects from the Spell & Trap zone. Now its effects are off there
(`CardInstance.absorbed`) and its own Equips go to the Graveyard when it is
absorbed; `tests/ritual.rs` has the crash and both rules.

## Step 5: the gate, passed (2026-12-25)

The run's `best.bpk` against the network shipped until then, alone, on fresh
seeds (the network on both sides; a deck-out win counts as a draw):

| Check | Result |
| --- | --- |
| Playing, 4,000 mirror games on the six enemy decks, the tuned deck and the run's best deck | 57.5% ±1.5 (49.3% to 67.4% per deck) |
| The run's best deck against the six enemy decks, 3,000 games | 81.0% ±1.4; `save_a_tuned_40` 55.2% ±1.8 |
| The same with the earlier network playing both sides, 1,800 games | 76.8% ±1.9; `save_a_tuned_40` 61.1% ±2.3 |
| The run's best deck against `save_a_tuned_40`, 2,000 games | 82.7% ±1.7 |
| A deck the network built alone (`ygo build-deck`, 16 tries, 30 s on the phone) | 76.2% ±1.5 against the enemy decks, 76.6% ±1.9 against `save_a_tuned_40` |

It ships as `data/networks/best.bpk`. In the best deck Dark Titan of Terror
was the weak card: of eight replacements a second Graceful
Charity did best, and on new games (6,000 each) the deck scores 82.0% ±1.0
with it against 79.8% ±1.0 before. That is `data/decks/owner_network_40.json`;
it beats the tuned deck 84.0% ±1.6.

## Merged with the other line of work (2026-12-25)

Steps 1 to 5 started from the `main` of 2026-11-28. Meanwhile `main` got the
game's complete card list (536), its real limits, 6-card hands, the owner's
two save slots in place of the enemy decks, a learned vector per card, the
league and a second deck builder (M8). The merge keeps both:

- A network can have the text inputs and the card table; files of either
  kind load. `Judge` reads the table too.
- `ygo build-deck` is M8's search; the network's own builder is now
  `ygo pick-deck` (`ygo_deckbuilder::picks`).
- `ygo train` takes the options of both. Decks are scored against the
  `--against` decks, else those in `data/decks`.

`tools/ship_check.py` on fresh seeds, this plan's network against the one on
`main`, under the merged rules: it fails, so `best.bpk` is `main`'s.

| Check | This plan's network |
| --- | --- |
| Alone, overall, 22,000 games | 48.71% ±0.66 |
| Alone, slot 3 mirror, 8,000 games | 51.55% ±1.10 |
| Alone, Exodia mirror, 8,000 games | 51.18% ±1.10 |
| Alone, slot 3 against Exodia, 6,000 games | 41.63% ±1.25 |
| With search, 600 games | 44.00% ±3.97 |

At building it is far ahead, as `main`'s network never learned it. Best of 16
decks each, against the two save slots and six held-out decks, 8,000 new
games, `best.bpk` playing: 84.1% ±0.8 against 23.7% ±0.9. So it ships as
`data/networks/builder.bpk`, for picking only.

`owner_network_40` broke the game's limits (3 Mirror Force, 3 Snatch Steal, 2
Dark Hole; each is limited to 1). The new one, `data/built/owner_network_40.json`,
is the 84.1% deck. It scores 68.8% against the owner's Exodia deck and 59.8%
against slot 3.

Next: joint training from `best.bpk` under the merged rules, until one
network passes at both jobs.

## Keeping the playing while it learns to pick (2026-12-25)

Joint training from `best.bpk` under the merged rules lost its playing at
once: a small round on the phone (100 search games, 10 new decks) gated
42.3% ±3.0 alone, as every generation trained on search games from this
network has (`docs/generalization-plan.md`). `ygo train --keep-playing`
takes the games from the best player itself, without search
(`selfplay::play_alone`), and teaches its own move probabilities, so
playing stays put while the deck picks are learned. The games also cost
about a second instead of a minute.

The same small round with it, two generations, `--from` the shipped
network, against the owner's two decks, `owner_network_40` and five
mutants of the owner's (`gen-decks --seed 101` and `102`):

| Generation | Playing alone against `best.bpk` (2,016 games) | Decks built from nothing (before) |
| --- | --- | --- |
| 1 | 49.4% ±2.2 | 15.2% (0.6%) |
| 2 | 49.3% ±2.2 | 41.0% (15.7%) |

### The Kaggle run (2026-12-26)

The same with `--build 20 --games 800 --buffer 2 --epochs 2 --patience 6` on
a T4: 14 generations in 57 minutes, about 3 minutes each, stopped by the
patience rule. Generation 8 is its best network (`checkpoints/kaggle-2`,
git-ignored). Decks built from nothing went from 0.5% to 73.4% in its gates.

Playing, `tools/ship_check.py`, seed 82000000, against `best.bpk`: **fails**.

| Test | Result |
| --- | --- |
| Alone, overall (12,000 games) | 46.77% ±0.89 |
| Alone, slot 3 mirror (4,000) | 49.43% ±1.55 |
| Alone, Exodia mirror (4,000) | 44.10% ±1.54 |
| With search, both mirrors (400) | 40.75% ±4.82 |

So playing was not fully kept: the gates (2,016 games, ±2.2) called 48.8%
"the same", and the last four generations gated 45.8% to 47.6%.

Picking, the best of 16 decks by each network (`--seed 930000 --games 50`),
`best.bpk` playing 4,000 new games (seed 94000000) against the owner's two
decks and six of `data/bench`:

| Deck | Score |
| --- | --- |
| picked by this network | 85.3% ±1.1 |
| picked by the earlier `builder.bpk` | 82.1% ±1.2 |
| the run's own best deck (`deck-1.json`) | **87.7% ±1.0** |
| `owner_network_40` before | 83.4% ±1.2 |

The run's best deck also beats the earlier `owner_network_40` 60.0% ±2.1,
slot 3 66.8% ±2.1 and Exodia 80.9% ±1.7 (2,000 games each, seed 92000000).
Shipped (owner, 2026-12-26): this network as `data/networks/builder.bpk`, for
picking only, and that deck as `data/built/owner_network_40.json`. The
earlier picker is `checkpoints/builder-1.bpk` (git-ignored).

Next, for one network: the games teach `best.bpk`'s moves but their results
as the value, which may be what hurts the search (not tested); teach its own
value too, and gate playing on more games.

### Teaching the value too (2026-12-26)

`play_alone` now also gives the best player's own value of each position as
the value target, and `--resume --keep-training` goes on from the latest
round. Kaggle T4, 176 rounds in 11.3 hours, from `builder.bpk` with
`best.bpk` as the teacher: `--keep-playing --keep-training --build 10 --games
2400 --buffer 1 --epochs 1 --learning-rate 1e-4 --gate-games 8000`. Round 172
is its best network (`checkpoints/kaggle-3`, git-ignored). Every gate played
48.7% to 51.3% (±1.1); held-out agreement with the teacher rose from 96.5% to
99.7%.

Playing, `tools/ship_check.py`, seed 83000000: as strong as `best.bpk`, so it
**fails** the rule, which asks for clearly better.

| Test | Result |
| --- | --- |
| Alone, overall (12,000 games) | 50.26% ±0.89 |
| Alone, slot 3 mirror (4,000) | 51.18% ±1.55 |
| Alone, Exodia mirror (4,000) | 49.62% ±1.55 |
| With search against `search.bpk`, both mirrors (400) | 32.25% ±4.58 |
| `best.bpk` itself, the same test (400) | 31.8% |
| With search against `best.bpk`, both mirrors (400) | 50.5% |

So with search it is what its teacher is. The run before scored 40.75% ±4.82
in that test, learning the results as the value: that did not hurt the search.

Picking, the best of 16 decks by each network (`--seed 931000 --games 50`),
`best.bpk` playing 4,000 new games (seed 95000000), the same eight opponents:

| Deck | Score |
| --- | --- |
| picked by this network | 88.2% ±1.0 |
| picked by `builder.bpk` | 84.2% ±1.1 |
| the run's `deck-1.json` | 88.4% ±1.0 |
| the run's `deck-8.json` | 89.0% ±1.0 |
| `owner_network_40` | 87.2% ±1.0 |

One network now does the work of `best.bpk` and `builder.bpk`, and replaced
both files (owner, 2026-12-26, an exception to the shipping rule: it is as
strong alone, not stronger). A copy cannot
beat its teacher, so the next session (started 2026-12-26, from this network)
learns from its own search games against `search.bpk`: `--keep-training
--build 10 --games 400 --iterations 400 --buffer 4 --epochs 1 --gate-games 400
--gate-iterations 100`.

The strongest deck of that run is `deck-4.json` (`tools/best_deck.py
checkpoints/kaggle-3/deck-*.json`, seed 96000000, the new `best.bpk` playing, a
deck-out counted as a draw): 90.0% ±0.7 against 88.9% ±0.7 for the deck before
it over 8,000 games each, and 54.4% ±1.5 against it over 4,000. It is
`data/built/owner_network_40.json` now, and the browser game offers it.
