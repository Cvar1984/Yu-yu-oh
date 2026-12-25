//! `ygo train`: AlphaZero-style generations (M6 steps 5 and 6). Each
//! generation the best network's search plays itself on the decks (mirror
//! games, each deck equally often, each side first in half), a candidate
//! trains from the best on the last `buffer` generations' games, and the
//! candidate plays the best, both alone (most likely action) or with
//! `gate_search` both searching, over `gate_games`: it becomes the best only
//! if its 95% interval lies above 50% (the M6 gate). Every candidate is saved as `gen-<g>.bpk` and the
//! best as `best.bpk` in `out`. With `against` decks, games pair each deck
//! with each of those instead of mirrors; with `keep_pieces`, the first
//! generations play under the Exodia bootstrap rule (`docs/exodia-plan.md`).
//! With `keep_training`, each generation plays and trains from the latest
//! candidate instead of the best, so gains add up even when no candidate
//! passes the gate; the gate still decides `best.bpk` (Network v2 run 2,
//! owner 2026-12-05).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use ygo_ai::mcts::MctsSettings;
use ygo_ai::neural::Net;
use ygo_data::Deck;
use ygo_engine::{DeckList, GameSetup, PlayerId};
use ygo_train::imitation::{self, Options};
use ygo_train::selfplay::{self, SelfPlayGame};

use crate::bots::Bots;
use crate::sim::{self, SimOptions};

pub struct TrainOptions<'a> {
    pub decks: &'a [Deck],
    /// Opponent decks: games pair each of `decks` with each of these; empty
    /// for mirror games.
    pub against: &'a [Deck],
    /// Generations (the first ones) played under the Exodia bootstrap rule.
    pub keep_pieces: usize,
    /// Play and train each generation from the latest candidate, not the
    /// best.
    pub keep_training: bool,
    pub out: &'a Path,
    pub generations: usize,
    /// Self-play games per generation.
    pub games: u32,
    /// Generations of games trained on.
    pub buffer: usize,
    pub explore_turns: u32,
    /// Train on the search's most visited move instead of its visit shares.
    pub hard_targets: bool,
    pub gate_games: u32,
    /// Stop after this many gates in a row keep the best; 0 never stops
    /// early.
    pub patience: usize,
    /// Gate with these search settings on both sides instead of alone:
    /// self-play can make a network a better guide for the search and a
    /// worse player alone (`docs/generalization-plan.md`).
    pub gate_search: Option<MctsSettings>,
    pub search: MctsSettings,
    pub train: Options,
    pub seed: u64,
    pub threads: usize,
}

/// What the gate measured: the candidate's score (draws count half) and
/// the half-width of its 95% interval.
pub struct Gate {
    pub score: f64,
    pub half: f64,
    pub games: u32,
}

impl Gate {
    pub fn passed(&self) -> bool {
        self.score - self.half > 0.5
    }
}

fn save(net: &Net, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    net.save(path)
}

/// The decks of the games: each of `decks` against each of `against`, or
/// mirrors when `against` is empty.
fn pairs<'a>(decks: &'a [Deck], against: &'a [Deck]) -> Vec<(&'a Deck, &'a Deck)> {
    if against.is_empty() {
        decks.iter().map(|d| (d, d)).collect()
    } else {
        decks
            .iter()
            .flat_map(|d| against.iter().map(move |o| (d, o)))
            .collect()
    }
}

/// The self-play schedule of a generation: for each game, the index of its
/// deck pair (of `n`) and who goes first. Pairs come in a seeded order, so
/// a generation's games spread over the decks instead of taking the first
/// deck's pairs first, and each generation goes on where the last stopped,
/// so a pool with more pairs than games a generation is covered over the
/// generations, each pair equally often. A pair's next game swaps who
/// goes first; games in a row alternate.
pub fn schedule(n: usize, games: u32, generation: usize, seed: u64) -> Vec<(usize, PlayerId)> {
    let mut order: Vec<usize> = (0..n).collect();
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    for i in (1..n).rev() {
        order.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
    }
    let n = n as u64;
    let offset = (generation as u64).saturating_sub(1) * u64::from(games);
    (0..u64::from(games))
        .map(|i| {
            let k = offset + i;
            (order[(k % n) as usize], PlayerId(((k / n + k) % 2) as u8))
        })
        .collect()
}

/// The gate plays at least this many games per thread on each side of a
/// pair (fewer keep the threads waiting for one game); with more pairs
/// than that allows, it plays an evenly spaced subset, the same every
/// generation, and both sides of each.
const GATE_GAMES_PER_THREAD: u32 = 2;

pub fn gate_pairs<'a>(
    pairs: &[(&'a Deck, &'a Deck)],
    games: u32,
    threads: usize,
) -> Vec<(&'a Deck, &'a Deck)> {
    let per_pair = 2 * GATE_GAMES_PER_THREAD * threads.max(1) as u32;
    let most = (games / per_pair).max(1) as usize;
    if pairs.len() <= most {
        return pairs.to_vec();
    }
    (0..most).map(|i| pairs[i * pairs.len() / most]).collect()
}

/// Plays `games` self-play games with `net`, worker `w` playing games
/// w, w + threads, ...
fn self_play(
    bots: &Bots,
    net: &Net,
    opts: &TrainOptions,
    generation: usize,
) -> Result<Vec<SelfPlayGame>, String> {
    let pairs = pairs(opts.decks, opts.against);
    let schedule = schedule(pairs.len(), opts.games, generation, opts.seed);
    let keep_pieces = generation <= opts.keep_pieces;
    let play = |i: u32| -> Result<SelfPlayGame, String> {
        let (pair, first) = schedule[i as usize];
        let (a, b) = pairs[pair];
        let seed = opts
            .seed
            .wrapping_add(generation as u64 * 1_000_000)
            .wrapping_add(u64::from(i));
        let mut setup = GameSetup::new([DeckList::from(a), DeckList::from(b)], seed);
        setup.first_player = Some(first);
        selfplay::play(
            bots.shared.clone(),
            &setup,
            net,
            &opts.search,
            opts.explore_turns,
            keep_pieces,
        )
        .map_err(|e| e.to_string())
    };
    let threads = opts.threads.clamp(1, opts.games.max(1) as usize);
    let played: Vec<Result<Vec<SelfPlayGame>, String>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|w| {
                let play = &play;
                scope.spawn(move || {
                    (w as u32..opts.games)
                        .step_by(threads)
                        .map(play)
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|h| h.join().expect("a self-play game panicked"))
            .collect()
    });
    let mut games = Vec::new();
    for p in played {
        games.extend(p?);
    }
    Ok(games)
}

/// The candidate against the best, both alone or, with `search`, both
/// searching, the games split over the deck pairs; in a pair of two decks
/// each network plays each deck.
#[allow(clippy::too_many_arguments)]
pub fn gate(
    bots: &Bots,
    candidate: &Path,
    best: &Path,
    pairs: &[(&Deck, &Deck)],
    games: u32,
    seed: u64,
    threads: usize,
    search: Option<&MctsSettings>,
) -> Result<Gate, String> {
    let mut searching;
    let (bots, kind) = match search {
        Some(s) => {
            searching = bots.clone();
            searching.mcts = s.clone();
            (&searching, "neural-search")
        }
        None => (bots, "neural"),
    };
    let (a, b) = (
        format!("{kind}:{}", candidate.display()),
        format!("{kind}:{}", best.display()),
    );
    let sides: Vec<(&Deck, &Deck)> = pairs
        .iter()
        .flat_map(|&(x, y)| {
            if std::ptr::eq(x, y) {
                vec![(x, y)]
            } else {
                vec![(x, y), (y, x)]
            }
        })
        .collect();
    let per_side = games.div_ceil(sides.len() as u32);
    let (mut won, mut drawn, mut total) = (0u32, 0u32, 0u32);
    for (i, (deck_a, deck_b)) in sides.into_iter().enumerate() {
        let tally = sim::run(
            bots,
            &SimOptions {
                deck_a,
                deck_b,
                bot_a: &a,
                bot_b: &b,
                games: per_side,
                seed: seed.wrapping_add(i as u64 * 100_000),
                max_turns: GameSetup::DEFAULT_MAX_TURNS,
                record_dir: None,
                threads,
            },
        )
        .map_err(|e| e.to_string())?;
        won += tally.total(0);
        drawn += tally.total(2);
        total += tally.total(0) + tally.total(1) + tally.total(2);
    }
    let score = (f64::from(won) + f64::from(drawn) / 2.0) / f64::from(total.max(1));
    let half = 1.96 * (score * (1.0 - score) / f64::from(total.max(1))).sqrt();
    Ok(Gate {
        score,
        half,
        games: total,
    })
}

pub fn run(bots: &Bots, start: Net, opts: &TrainOptions) -> Result<Net, String> {
    let best_path: PathBuf = opts.out.join("best.bpk");
    let mut best = start;
    save(&best, &best_path)?;
    let mut latest = best.clone();
    let mut buffer: VecDeque<Vec<SelfPlayGame>> = VecDeque::new();
    let mut failed = 0;
    for generation in 1..=opts.generations {
        let started = std::time::Instant::now();
        let base = if opts.keep_training { &latest } else { &best };
        let games = self_play(bots, base, opts, generation)?;
        let decisions: usize = games.iter().map(|g| g.targets.len()).sum();
        let rule = if generation <= opts.keep_pieces {
            " (Exodia bootstrap rule)"
        } else {
            ""
        };
        println!(
            "generation {generation}: {} self-play games{rule}, {decisions} decisions, {:.0}s",
            games.len(),
            started.elapsed().as_secs_f64()
        );
        buffer.push_back(games);
        while buffer.len() > opts.buffer.max(1) {
            buffer.pop_front();
        }
        let all: Vec<&SelfPlayGame> = buffer.iter().flatten().collect();
        let shared = bots.shared.clone();
        let candidate = imitation::train_on(
            base.clone(),
            all.len(),
            &|i| selfplay::samples(all[i], &shared, opts.hard_targets),
            &opts.train,
            &mut |e| {
                println!(
                    "  epoch {}: {} samples, loss {:.3}, held-out agreement {:.1}% and value error {:.3} ({} decisions), {:.0}s",
                    e.epoch,
                    e.samples,
                    e.loss,
                    100.0 * e.agreement,
                    e.value_error,
                    e.held_out,
                    e.seconds
                );
            },
        )
        .map_err(|e| e.to_string())?;
        let path = opts.out.join(format!("gen-{generation}.bpk"));
        save(&candidate, &path)?;
        let g = gate(
            bots,
            &path,
            &best_path,
            &gate_pairs(
                &pairs(opts.decks, opts.against),
                opts.gate_games,
                opts.threads,
            ),
            opts.gate_games,
            opts.seed.wrapping_add(generation as u64 * 7_919),
            opts.threads,
            opts.gate_search.as_ref(),
        )?;
        let verdict = if g.passed() {
            "promoted"
        } else {
            "kept the best"
        };
        println!(
            "  gate{}: candidate {:.1}% ±{:.1} against the best over {} games: {verdict}",
            if opts.gate_search.is_some() {
                " (both searching)"
            } else {
                ""
            },
            100.0 * g.score,
            100.0 * g.half,
            g.games
        );
        if g.passed() {
            best = candidate.clone();
            save(&best, &best_path)?;
            failed = 0;
        } else {
            failed += 1;
        }
        latest = candidate;
        if opts.patience > 0 && failed >= opts.patience {
            println!("stopped: {failed} gates in a row kept the best (--patience)");
            break;
        }
    }
    Ok(best)
}
