# M6 plan: neural policy and value, self-play training

Gate (handoff): **each promoted checkpoint beats the previous one.** A
candidate is promoted only if it beats the current best over enough games
for a 95% interval that excludes 50% (handoff, Testing: bot evaluation).

Status (2026-11-28): **gate passed** (gate report below): each shipped
network beats the one before it on fresh seeds. Owner (2026-11-24): burn is
the library; the plan is approved.

## Gate report (2026-11-28)

`tools/ladder.py`: one bot against each opponent bot, the same deck on both
sides, on the eight decks (`save_a_tuned_40`, `save_a_owner_current_40`, the
six enemy decks), each player first in half the games, seeds never used in
training or promotion. Draws count half; 95% intervals.

The chain of shipped networks (`data/networks/best.bpk` over time; the
checkpoints are local, git-ignored, matched to the shipped files by SHA-256):

| Shipped | Against the one before | Games | Result |
| --- | --- | --- | --- |
| 1. `owner-2` (imitation of search, `bb77076`) | the old bots (step 5) | 6,000 | beat all 14 |
| 2. self-play best, base widths (`ea7145f`) | `owner-2` | 2,000 (seed 780000) | **66.65% ±2.07** |
| 3. self-play best, wide (`d5d840a`, shipped now) | 2 | 2,000 (seed 777000) | 51.40% ±2.19 |
| | 2 | 4,000 (seed 779000) | **52.18% ±1.55** |

Each link's interval excludes 50% (the third on the larger run; the smaller
one touches it). The third network's lead is small and comes from the enemy
decks: on the owner's two decks it is level with the second (47.6% to 49.6%
across both runs, every interval containing 50%).

The ladder for the shipped network (`network`, seeds 777000 and 778000):

| Opponent | Games | Shipped network wins |
| --- | --- | --- |
| `random` | 2,000 | 99.10% ±0.41 (96.4% to 100% per deck) |
| `owner-2` (shipped 1) | 2,000 | 68.00% ±2.04 (56.4% to 80.0% per deck) |
| shipped 2 | 6,000 (both runs) | 51.92% ±1.26 |
| itself with search (`network-search` against `network`) | 400 | the search wins 58.25% ±4.83 |

Speed here (4 cores): about 45 games a second with the network alone on
both sides, about 1 with search on one side.

## Step 1: the library trial (done)

Owner (2026-11-16): training hardware is likely NVIDIA; pick the crate
with a trial. Owner (2026-11-24): run it in this environment. This cloud
container has 4 CPU cores, 15 GB of memory and no GPU, so the trial ran on
CPU; the CUDA half is ready to rerun on the owner's machine
(`--features cuda`, `tools/nn_spike/README.md`).

The same model in each library (`tools/nn_spike/`), shaped like M6's
network: up to 80 visible cards as feature vectors through a per-card net
and averaged, game-level numbers, a state MLP, one logit per legal action
scored from its own features (8 to 32 actions, the rest masked), and a
value head. It learns a synthetic task with a known answer, 300 Adam steps
on batches of 256, release build:

| | candle 0.11.1 (CPU) | burn 0.22.1 (`flex` CPU backend) |
| --- | --- | --- |
| Right action after training | 98.1% (from 12.5%) | 98.4% (from 7.6%) |
| Value loss after training | 0.067 (from 1.12) | 0.052 (from 1.01) |
| Training, samples/s (3 runs) | 984, 993, 1,032 | 3,199, 2,691, 2,857 |
| One decision, batch 1 (3 runs) | 501, 551, 564 µs | 73, 75, 76 µs |
| Cores used | about 1 | about 1 |
| Builds for the browser (wasm32) | yes, with `getrandom`'s `wasm_js` flag | yes, as is |
| Clean release build | 59 s, 159 crates | 89 s, 173 crates |
| CUDA | `--features cuda` (needs the CUDA toolkit) | `--features cuda` (CubeCL, needs the CUDA toolkit) |
| Training API | autograd and AdamW; the loop by hand | autograd, optimizers, `Module` derive, records |

tch-rs (libtorch) was not tried: its download host is blocked here, it
needs a 2 GB C++ library, it cannot build for the browser, and burn 0.22
itself deprecated its libtorch backend.

**Recommendation: burn.** It learns as well as candle and was 3 times
faster to train and 7 times faster per decision on this CPU, which matters
twice: self-play runs one game per core, and a bot decides many times a
game. It builds for the browser without extra flags, and its CUDA backend
is a feature flag. Its cost is a heavier build (30 s more from clean).
Its API moved in 0.22 (no backend type parameter; the old CPU backend is
deprecated for `flex`), so we pin the version. The CUDA speed has to be
measured on the owner's machine before long training runs.

One model lesson from the trial: summing the card vectors saturated the
value head's tanh (its loss stayed at 2.0); averaging them fixed it. M6
averages, or normalises, every pooled set.

## Steps 2 to 7

2. **Encoding** (`ygo-ai`, no new dependency). From a `PlayerView`
   only, so no hidden card ever reaches the network:
   - each visible card: kind, Spell/Trap subtype, Level, ATK and DEF
     (current and printed), attribute, Type, owner, controller, place,
     position, and its script's features: effect kinds and speeds, tags,
     hooks, once-per-turn; face-down cards the viewer cannot see get a
     "hidden" vector. No slot per card id, so a ban list change or a
     new script does not break a trained model (handoff);
   - the game: Life Points, turn, phase, who moves, counts per zone, the
     chain, the open window, the decision kind;
   - each legal action: its kind plus the features of the cards it
     names (the card, targets, costs, tributes, attack target).
   Tests: two games that look the same to the decider encode the same
   (`PlayerView::sample`, as `tests/view.rs` does); every action of
   random games encodes.
   **Done (2026-11-24):** `crates/ygo-ai/src/encode.rs`, `encode(&PlayerView)`:
   132 numbers per card (`CARD_F`), 66 for the game (`GLOBAL_F`) and 429
   per legal action (`ACTION_F`: its kind and details, then the card
   vectors of its subject, the mean of its targets and the mean of its
   costs or Tributes). Types, attributes and tags keep reserved slots
   (`Tag::ALL`, whose order a test pins), so a slot never changes meaning.
   The engine gained `Tag::ALL` and `PlayerView::shared` (public data).
   Tests (`crates/ygo-ai/tests/encode.rs`): 5,894 decisions of 30 random
   whole-pool games encode with the right sizes and finite numbers (up to
   115 cards and 52 legal actions), and at every decision of 15 more
   games a sample that looks the same to the decider encodes the same.
   Speed: 5.7 µs per decision (release, one core, 10,134 decisions of 50
   random games), next to about 75 µs for the trial network.
   **Additions (owner, 2026-11-24), after reviewing what the bot sees:**
   - its own Deck: the cards left, never their order
     (`PlayerView::own_deck`), as card vectors with the place "Deck";
   - memory (`ygo-engine/src/memory.rs`): a card it saw that is hidden
     again (bounced to the opponent's hand, turned face-down, shown by a
     reveal or a private look) stays known while it stays there; it is
     forgotten when the card moves, enters a Deck or changes identity
     (Magical Hats). The sampler keeps remembered cards, so search and
     lookahead bots know them too. Cost: 4.0% more instructions in random
     games, 3.0% for the Beatdown bot (callgrind; a first version cost
     57%, the bit-set one replaced it);
   - each lingering effect as a 305-number vector (`LINGER_F`): its kind
     (32 reserved slots), the player and card it names, its ATK/DEF change,
     turns left, and its source card;
   - current Types (`Observation::types`: DNA Surgery, D. Tribe);
   - the house rules: 25 numbers in the game vector.
   Card vectors are now 133 numbers (a "Deck" place), the game vector 91.
   Tests: sizes over 5,894 decisions (up to 122 cards, 52 actions and 5
   lingering effects), samples encode the same (lingering included), a
   D. Tribe Type change reaches the vector (and the test fails without
   it), memory tests in `ygo-cards/tests/memory.rs`. Encoding takes 13.4 µs
   a decision (release, Removal against Big Beatdown).
   Found on the way: the sampler redealt a card face-up in a Deck
   (Parasite Paracide); it is public now. Still left out on purpose: the
   meaning of a question's options (only their order).
3. **Network and neural bot** (`ygo-ai`, burn behind a cargo feature
   `neural`, so the browser build and the other crates stay as they are
   until they want it). `NeuralPlayer` implements `Player`: the policy
   picks among the legal actions, the value scores positions.
   Checkpoints are files in `checkpoints/` (git-ignored).
   **Done (2026-11-24):** `crates/ygo-ai/src/neural.rs` behind the
   `neural` feature (burn pinned at `=0.22.1`, CPU `flex` backend; the
   CLI turns the feature on through `ygo-play`, the browser build does
   not). `Net`: a per-card net (133→128→128) averaged over the cards in
   play and, apart, over the decider's own Deck; a lingering-effect net
   (305→64→64) averaged; state MLP (411→256→256); each action scored
   from its features plus the state (429→128, one logit); value head
   (256→1, tanh). `Inputs` pads a batch with masks. `NeuralPlayer`
   implements `Player` (most likely action, or sampled at a
   temperature); `evaluate` gives the logits and the value. Checkpoints:
   `Net::save` writes next to the file and renames it into place,
   `Net::load` reads it whole into memory (burn reads lazily otherwise,
   which a test caught), 1.26 MB; `checkpoints/` is git-ignored. Bot
   name `neural:<checkpoint>` in `ygo play` and `ygo sim`.
   Tests (`crates/ygo-ai/tests/neural.rs`, `crates/ygo-cli/tests/neural.rs`):
   an untrained bot plays whole games with legal actions; a padded batch
   gives what each decision alone gives (to 1e-4); checkpoints round-trip
   exactly and a missing one is a clear error; 30 Adam steps halve the
   loss on a fixed batch; `ygo sim` plays a saved network by name.
   Untrained (random weights, greedy) against the random bot: 26.0% ±6.1
   (200 games, Removal against Big Beatdown); 27 games/s with one neural
   side, about 0.3 ms a neural decision.
4. **Imitation start** (`ygo-train`). Record games of the lookahead and
   search bots on the six enemy decks; train the policy on their choices
   and the value on the results. Check: the imitating bot against the
   plain heuristic bot with `ygo sim`.
   **Done (2026-11-24, owner: "both" teachers):** `ygo-train`'s
   `imitation` module and `ygo imitate <record dirs> --out <checkpoint>`.
   Records stay small (the actions); each epoch replays them and encodes
   every decision of a teacher (a player whose label is not `random`, or
   `--teachers` prefixes) that had a choice, with the action it took and
   the result for it, mixing them in a pool of 2,048 before batches of
   128 (Adam, 1e-3). One record in ten is held out; epoch 0 is the
   untrained baseline.
   Data (`tools/imitation_data.sh`): 4,800 lookahead games (Beatdown
   against Control style; the six enemy mirrors, 500 each, and six cross
   pairs, 300 each) and 1,200 search games (search against
   search-with-Control-playouts, the six mirrors, 200 each), 66 MB.
   Training (4 epochs, 444,338 samples each, about 400 s an epoch on one
   core): held-out agreement with the teacher 32.9% untrained, then
   69.6%, 71.3%, 71.5%, 72.0%; value error 1.021, then 0.817 to 0.838.
   Strength (`tools/neural_eval.sh`, `checkpoints/imitation-1.bpk`, each
   enemy mirror, 500 games, seed 90000):

   | Deck | Network vs plain Beatdown | Network vs lookahead Beatdown | Lookahead vs plain (same seeds) |
   | --- | --- | --- | --- |
   | E1 Toon | 46.2% ±4.4 | 37.6% ±4.2 | 61.2% ±4.3 |
   | E2 Special Summon | 44.4% ±4.4 | 42.2% ±4.3 | 51.4% ±4.4 |
   | E3 Removal | 71.0% ±4.0 | 46.2% ±4.4 | 72.0% ±3.9 |
   | E4 Big Beatdown | 61.4% ±4.3 | 47.2% ±4.4 | 61.8% ±4.3 |
   | E5 DARK + Plasma Zone | 56.8% ±4.3 | 47.4% ±4.4 | 56.6% ±4.3 |
   | E6 Gate Guardian | 49.6% ±4.4 | 42.4% ±4.3 | 57.6% ±4.3 |
   | Pooled (3,000 games) | 54.9% ±1.8 | 43.8% ±1.8 | 60.1% ±1.8 |

   The network, one forward pass a decision and no search, beats the
   plain heuristic bot (its interval excludes 50%) and matches the
   lookahead bot's result on the Removal, Big Beatdown and DARK decks; it
   trails on Toon, Special Summon and Gate Guardian, the decks with summon
   procedures and combos. Agreement stops rising after the second epoch,
   so more of the same data adds little; self-play (step 5) is the next
   source of strength.
5. **Self-play** (`ygo train --config <file>`). The search bot guided by
   the network (policy as priors, value at the leaves, AlphaZero-style)
   plays itself; games go to a replay buffer; the network trains on the
   search's visit counts and the results; a candidate checkpoint is saved
   every N games.
   **Started (2026-11-24), owner's goal: "train the network bot against
   everyone until it's better than every bot with the same deck"**, the
   owner's screenshot deck (40 cards, save A; not yet in `data/decks`,
   whether to save it as `save_a_owner_current_40` is the owner's call)
   on both sides.
   - Network for this deck, `owner-1`: `imitation-1` trained 3 more
     epochs on 16,000 lookahead mirrors and 2,000 search games with the
     deck (held-out agreement 88.7%, value error 0.693). Alone (greedy) it
     beats random, the six plain styles (64.8% to 74.8%) and four
     lookahead styles, but not lookahead Beatdown (45.0%), lookahead Burn
     (48.5%) or search (47.0%, 200 games). Its value head is too weak to
     search with (`neural-lookahead:` lost to both).
   - **`neural-search:<checkpoint>`**: the search bot with the policy as
     its prior. `SearchPlayer::with_prior` (a `Prior` trait): the moves of
     the decision being made are picked by PUCT (average result plus
     `prior_weight` × prior × sqrt(visits) / (1 + the move's visits), a
     move not yet tried starting from the average so far); deeper moves
     keep UCB1, playouts stay heuristic. One forward pass a decision.
     `prior_weight` against the plain search bot (400 games, seed 8800):
     0.1 59.5%, 0.25 60.2%, 0.5 58.0%, 1 55.0%, 2 50.5%; default 0.25.
     Control, the same PUCT with a flat prior: 49.0% (0.25) and 47.0% (1),
     so the gain is the network's.
   - Ladder (`tools/neural_ladder.sh`, seed 7700, 400 games each, the
     network-guided search with `owner-1` as player A):

     | Opponent | Result |
     | --- | --- |
     | random | 99.5% ±0.7 |
     | heuristic Beatdown, Control, Stall | 71.5% ±4.4, 75.5% ±4.2, 77.5% ±4.1 |
     | heuristic Burn, Exodia, Patient | 73.5% ±4.3, 81.2% ±3.8, 78.5% ±4.0 |
     | lookahead Beatdown, Control, Stall | 63.5% ±4.7, 62.3% ±4.8, 64.2% ±4.7 |
     | lookahead Burn, Exodia, Patient | 64.5% ±4.7, 68.8% ±4.5, 65.8% ±4.7 |
     | search | 53.0% ±4.9; then 2,000 games (seed 400000): **57.8% ±2.2** |

     Every interval excludes 50%. Against search, all 2,800 games pooled:
     57.5%. Speed: 4 to 13 games/s on 4 cores (the plain search bot: 10).
   - Expert iteration, round 1: those 2,000 games plus 2,000 mirrors of the
     network-guided search, `owner-1` trained on its moves (3 epochs,
     learning rate 3e-4, 171,944 samples): `owner-2`. As the prior of the
     guided search it is no better (56.9% ±2.2 against search on the same
     seeds), but **alone it is the strongest network** (below).
   - **The network alone (greedy, `neural:checkpoints/owner-2.bpk`) beats
     all 14 reference bots** (2,000 games each, seed 12000; owner-2 was
     picked on seed 31000, so this run is a fresh check):

     | Opponent | Result |
     | --- | --- |
     | random | 99.0% ±0.4 |
     | heuristic Beatdown, Control, Stall | 66.3% ±2.1, 70.8% ±2.0, 76.0% ±1.9 |
     | heuristic Burn, Exodia, Patient | 68.7% ±2.0, 80.6% ±1.7, 74.9% ±1.9 |
     | lookahead Beatdown, Control, Stall | 54.2% ±2.2, 60.4% ±2.1, 64.7% ±2.1 |
     | lookahead Burn, Exodia, Patient | 57.2% ±2.2, 69.8% ±2.0, 63.8% ±2.1 |
     | search | 53.5% ±2.2 |

     The closest two on three seeds (12000, 31000, 55000), 6,000 games
     each: search 53.3%, 53.5%, 54.4%, pooled **53.75% ±1.26**; lookahead
     Beatdown 55.1%, 54.2%, 57.3%, pooled 55.6%. `owner-1` alone had been
     49.9% against lookahead Beatdown (2,000 games).
   - What did not help:
     - `ygo distill` (`ygo_train::distill`, DAgger): the network plays the
       14 bots itself, the guided search with the same network as prior
       labels each of its decisions with its visit shares, and the network
       trains on all labelled games so far (2,800 games a round; the
       search's move played in 50%, then 25%, then 0% of decisions).
       Against lookahead Beatdown (2,000 games, seed 12000): `owner-1`
       49.9%, round 1 51.6%, round 2 54.4%, round 3 50.8%, round 4 44.6%
       (seed 31000). Round 2 reached 53.5% against search on one seed and
       50.0% on another. Later rounds got worse, likely because the
       teacher's visits lean on the student's own prior, so its mistakes
       feed back; a fixed teacher and its move as the target (how
       `owner-2` was made) did better.
     - `owner-3`: `owner-2` trained 3 more epochs on 5,400 more guided-search
       games against the hardest opponents (9,400 in all): agreement stayed
       at 83.5%, and alone it scored 53.5%, 54.6% and 52.1% against
       lookahead Beatdown, Burn and search (seed 31000), no better than
       `owner-2` (55.1%, 56.2%, 53.3%). Agreement with the teacher has
       levelled off near 83%: a larger network is the next lever.
   **The network only (owner, 2026-11-25: "train the ML bot and delete
   the other bots"; then AlphaZero-style self-play, ship the network,
   the network in the browser).** In five parts:
   1. *Ship the network (done):* `owner-2` is `data/networks/best.bpk`,
      the bot `network` and the default opponent of `ygo play`
      (`--network` names another file).
   2. *AlphaZero search (done):* `ygo_ai::mcts::MctsPlayer` replaces the
      heuristic playouts: PUCT at every node with the network's priors,
      new positions judged by the network's value, finished games by the
      result. Bot names `network-search` and `neural-search:<checkpoint>`;
      100 iterations by default. Exploration weight against the network
      alone (400 games each): 0.25 63.7%, 0.5 64.8%, 0.75 66.8%, 1.5 63.0%,
      3 60.2%; 0.75 kept. Last measurement against the old bots (owner's
      deck, 400 games, 100 iterations): **71.5% ±4.4 against the playout
      search bot, 70.5% ±4.5 against lookahead Beatdown, 71.5% ±4.4
      against lookahead Burn**; 3 to 8 games/s on 4 cores.
   3. *Remove the old bots (done):* the heuristic, lookahead and playout
      search bots (`heuristic.rs`, `search.rs`, `eval.rs`), their styles and
      card values (`config/styles.toml`, `config/card_values.toml` and
      their loaders), `ygo audit`, `neural-lookahead`, `ygo distill`, and
      `tools/deck_eval.sh`, `deck_search.py`, `imitation_data.sh`,
      `neural_eval.sh`, `neural_ladder.sh`. The browser offers the random
      bot until part 5. Bots left: `network`, `network-search`, `random`,
      `neural:<checkpoint>`, `neural-search:<checkpoint>`.
   4. *Self-play (`ygo train`, done):* each generation the best network's
      search plays itself (mirror games on the given decks; moves drawn by
      visits in the first 4 turns), a candidate trains from the best on the
      last 3 generations' games (visit shares and results, 2 epochs), and
      it plays the best, both alone, over 2,000 games: promoted only if
      its 95% interval lies above 50%. Checkpoints in `checkpoints/train/`.
      First run (2026-11-25): the owner's screenshot deck and the six enemy
      decks, 6 generations of 840 games at 100 iterations, about 11 minutes
      a generation on 4 cores:

      | Generation | Gate against the best | |
      | --- | --- | --- |
      | 1 | 58.7% ±2.2 | promoted |
      | 2 | 52.8% ±2.2 | promoted |
      | 3 | 51.9% ±2.2 | kept the best |
      | 4 | 52.2% ±2.2 | promoted |
      | 5 | 50.0% ±2.2 | kept the best |
      | 6 | 54.3% ±2.2 | promoted |

      The final best against the shipped `owner-2`, both alone, 2,000 games
      a deck on fresh seeds (444000): the owner's deck 57.2% ±2.2, E1 Toon
      74.2%, E2 Special Summon 74.2%, E3 Removal 68.6%, E4 Big Beatdown
      68.1%, E5 DARK 57.6%, E6 Gate Guardian 69.8% (each ±1.9 to ±2.2).
      With search (`network-search`, 400 games, the owner's deck) 54.2%
      ±4.9. It replaced `data/networks/best.bpk`. Held-out value error
      stays near 0.8: the value head is still the weak part.
      Runs 2 to 4 (2026-11-25, from that network, the owner's two save A
      decks `save_a_tuned_40` and `save_a_owner_current_40` and the six
      enemy decks, 800 games a generation) promoted nothing: six candidates
      in a row scored 48.1% to 49.9% against the best. Run 2: visit shares,
      100 iterations, learning rate 3e-4 (48.8%, 48.1%, 48.8%); run 3: 200
      iterations, learning rate 1e-4 (48.2%); run 4: `--hard-targets`
      (learn only the search's most visited move), 200 iterations (49.9%,
      49.4%). Agreement with the search stayed near 86%.
   6. *A wider network (owner, 2026-11-25):* `Widths::WIDE` doubles every
      hidden layer (4.1 MB file); `Net::load` finds a file's widths by
      trying each, so base checkpoints still load. Bootstrap: 8,000 games of
      the shipped network's search against itself (1,000 a deck, 100
      iterations), then `ygo imitate --wide` from scratch, 4 epochs of
      762,747 samples (about 25 minutes each): held-out agreement 31.3%,
      then 83.5%, 84.3%, 84.9%, 85.3%; value error 0.998, then 0.824.
      `wide-1` alone against the shipped network alone, 250 games a deck:
      47.3% ±2.2 (imitation only; the shipped network had self-play on top).
      Found on the way: a Gate Guardian mirror never ended because Suijin's
      "once while face-up" was counted on resolution, so in the Damage Step
      the effect chained to itself forever; Sanga, Kazejin and Suijin now
      count it at activation (rulings test extended).
      Self-play from `wide-1` (first run's recipe: visit shares, 100
      iterations, learning rate 3e-4; the eight decks, 800 games a
      generation, about 35 minutes each): gates 50.0%, 50.5%, 50.1%,
      **52.8% (promoted)**, 49.2%, 51.1%. The wide network learns its
      search better than the base one did (held-out agreement 89%, value
      error 0.70 to 0.74, against 86% and about 0.8). Its best against the
      shipped network, both alone, 250 games a deck on fresh seeds: 51.9%
      ±2.2 (ahead on six of the eight decks), short of the gate, so
      `data/networks/best.bpk` stayed. A second wide run from that best
      (same recipe): gates 49.5%, 49.9%, 51.4%, **52.9% (promoted)**, 49.5%,
      50.8%. Its best against the shipped network, both alone, 250 games a
      deck on fresh seeds: **53.4% ±2.2** (ahead on seven of the eight
      decks), and 53.1% ±2.2 on a second seed set (4,000 games pooled:
      53.25% ±1.55); with search on both sides 53.0% ±6.9 (200 games,
      `save_a_tuned_40`). It passes the gate and is now
      `data/networks/best.bpk` (wide, 4.1 MB). In the browser (WebAssembly,
      Node): 12 ms a human move against `network`, 666 ms against
      `network-search` (base: 16 ms and 222 ms); the page is 7.9 MB.
   5. *The network in the browser (done):* `scripts/build-web.sh` ships
      `data/networks/best.bpk` as `data/network.bpk`; the page hands its
      bytes to the engine (`ygo_set_network`, `Host::set_network`) before
      `init`, which then offers `network` (the default), `network-search`
      and `random`. The WebAssembly module (3.7 MB) imports wasm-bindgen
      glue that burn's dependencies link; the page answers the two it uses
      (random bytes for hash tables from `crypto.getRandomValues`, and the
      panic message) and stubs the rest with an error naming the import
      (none is called on the CPU). The search reads the clock only with a
      time limit: `wasm32-unknown-unknown` has none and panicked. Measured
      in headless Chromium: 10 ms an engine move against `network`, 30 ms
      with the page's rendering; in Node, 222 ms a human move against
      `network-search` (100 iterations). Whole duels against both play
      to the end with no errors.
6. **Promotion and the gate.** Each candidate plays the current best
   (2,000 games, each player first in half); promoted only if the 95%
   interval excludes 50%. A ladder report beside it: random, the
   network alone and with search, and the six enemy decks.
7. **Docs and gate report.** CLAUDE.md, this plan's progress, the numbers.

Where it runs: the pipeline is built and checked here at small scale on
CPU. Long training runs belong on the owner's NVIDIA machine.

**Training on the GPU (2026-12-24).** The CLI built with `--features cuda`
takes `--device cuda` (or `cuda:<n>`) in `ygo imitate` and `ygo train`; the
default is `cpu`, and without the feature the name is a clear error, as is
a GPU the driver does not list. The device is where the gradient steps and
the held-out evaluation run (`imitation::Options.device`); `train_on` hands
the network back on the CPU, so checkpoints, self-play, the gate and the
bots are as before. Self-play asks the network about one position at a
time, which a GPU does not speed up: that needs evaluations batched across
games first. The build does not need the CUDA toolkit; running does (the
driver and NVRTC). The first build downloads burn's LLVM bundle from GitHub
(Linux, macOS and Windows only). Not yet run on a GPU: on the owner's
machine,

```sh
cargo test --release -p ygo-cli --features cuda -- --ignored   # one tiny generation on the GPU
cargo run --release -p ygo-cli --features cuda -- train data/decks/<deck>.json --device cuda
```
