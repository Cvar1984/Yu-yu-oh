//! `ygo train`: AlphaZero-style generations (M6 steps 5 and 6). Each
//! generation the network's search plays itself on the decks (mirror
//! games, each deck equally often, each side first in half), a candidate
//! trains from the network on the last `buffer` generations' games, and
//! the candidate plays the best player, both alone (most likely action),
//! over `gate_games`: it replaces it only if its 95% interval lies above
//! 50% (the M6 gate). Every candidate is saved as `gen-<g>.bpk` and the
//! network as `best.bpk` in `out`.
//!
//! With `Building` the network also learns to build decks
//! (`docs/one-model-plan.md`, step 4). Each generation it proposes decks,
//! which are scored against the opponents; half the self-play games are a
//! good built deck against an opponent's; the candidate trains on the
//! games and the scored decks together; and it is adopted when it is
//! clearly better at playing or at building and not clearly worse at the
//! other. One fixed player scores every deck: the last network that won
//! the gate at playing (`player.bpk`). When that changes, the good decks
//! are scored again and the others forgotten. The good decks are saved as
//! `deck-<n>.json`, best first.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_ai::mcts::MctsSettings;
use ygo_ai::neural::{Net, cpu};
use ygo_data::{CardId, Deck};
use ygo_deckbuilder::build::{build, forecast};
use ygo_deckbuilder::pool::Pool;
use ygo_deckbuilder::score::{Score, score};
use ygo_engine::{DeckList, GameSetup, PlayerId};
use ygo_train::building::{Archive, propose};
use ygo_train::imitation::{self, Options, Picks};
use ygo_train::selfplay::{self, SelfPlayGame};

use crate::bots::Bots;
use crate::sim::{self, SimOptions};

pub struct TrainOptions<'a> {
    pub decks: &'a [Deck],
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
    pub search: MctsSettings,
    pub train: Options,
    pub seed: u64,
    pub threads: usize,
    /// Learn to build decks too.
    pub building: Option<Building<'a>>,
}

/// How the network learns to build decks beside playing.
pub struct Building<'a> {
    pub pool: Pool,
    /// The decks a built one is scored against.
    pub opponents: &'a [Deck],
    /// Decks to start from; those of another size than the pool's are left
    /// out.
    pub start: &'a [Deck],
    /// New decks scored per generation.
    pub proposals: usize,
    /// Games against each opponent, per deck and measurement.
    pub games: u32,
    /// How many of the best decks teach the picks.
    pub teach: usize,
    /// Samples per deck and epoch.
    pub parts: usize,
    /// How much proposed decks vary.
    pub temperature: f32,
    /// Decks the candidate and the network each build from nothing for
    /// the gate.
    pub gate_decks: usize,
}

impl<'a> Building<'a> {
    pub fn new(pool: Pool, opponents: &'a [Deck], start: &'a [Deck]) -> Self {
        Self {
            pool,
            opponents,
            start,
            proposals: 20,
            games: 20,
            teach: 8,
            parts: 8,
            temperature: 0.7,
            gate_decks: 8,
        }
    }
}

/// How a candidate compares: its 95% interval lies above, around or below
/// "the same".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Better,
    Same,
    Worse,
}

/// The judgement of a measurement `mean` +- `half` against `even`.
pub fn verdict(mean: f64, half: f64, even: f64) -> Verdict {
    if mean - half > even {
        Verdict::Better
    } else if mean + half < even {
        Verdict::Worse
    } else {
        Verdict::Same
    }
}

/// Whether a candidate replaces the network: clearly better at one job,
/// not clearly worse at the other.
pub fn adopted(playing: Verdict, building: Verdict) -> bool {
    use Verdict::{Better, Worse};
    (playing == Better || building == Better) && playing != Worse && building != Worse
}

/// What the gate measured: the candidate's score (draws count half) and
/// the half-width of its 95% interval.
pub struct Gate {
    pub score: f64,
    pub half: f64,
    pub games: u32,
}

impl Gate {
    pub fn verdict(&self) -> Verdict {
        verdict(self.score, self.half, 0.5)
    }
}

/// Seeds of everything measured lie far from the self-play games', and
/// each generation's from the others'.
fn measuring_seed(opts: &TrainOptions, generation: usize, what: u64) -> u64 {
    opts.seed
        .wrapping_add(1 << 40)
        .wrapping_add(generation as u64 * 100_000_000)
        .wrapping_add(what * 10_000_000)
}

/// Building during a run: the scored decks and the player that scores.
struct Workshop<'a> {
    bots: &'a Bots,
    b: &'a Building<'a>,
    opponents: Vec<DeckList>,
    threads: usize,
    archive: Archive,
}

impl Workshop<'_> {
    fn score(&self, player: &Net, main: &[CardId], seed: u64) -> Result<Score, String> {
        score(
            &self.bots.shared,
            player,
            &self.b.pool.list(main),
            &self.opponents,
            self.b.games,
            seed,
            self.threads,
        )
    }

    /// Scores the good decks again, on new games: the best of many decks
    /// is partly luck. With `afresh` (another player) their old games no
    /// longer count and the other decks are forgotten.
    fn measure_good(&mut self, player: &Net, seed: u64, afresh: bool) -> Result<(), String> {
        let n = self.archive.good().len();
        if afresh {
            self.archive.decks.truncate(n);
        }
        for i in 0..n {
            let new = self.score(player, &self.archive.decks[i].main, seed)?;
            let old = &mut self.archive.decks[i].score;
            if afresh {
                *old = new;
            } else {
                old.add(&new);
            }
        }
        self.archive.sort();
        Ok(())
    }

    /// Lets `net` propose new decks and scores them; prints how they did
    /// and how well it foresaw it.
    fn propose(&mut self, net: &Net, player: &Net, seed: u64) -> Result<(), String> {
        let started = std::time::Instant::now();
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut fresh: Vec<(Vec<CardId>, Score)> = Vec::new();
        let mut off = 0.0;
        for _ in 0..self.b.proposals {
            let mut main = propose(
                net,
                &cpu(),
                &self.b.pool,
                self.archive.good(),
                self.b.temperature,
                &mut rng,
            )?;
            main.sort_unstable();
            if self.archive.contains(&main) || fresh.iter().any(|f| f.0 == main) {
                continue;
            }
            let s = self.score(player, &main, seed)?;
            off += (forecast(net, &cpu(), &self.b.pool, &main) - s.mean()).abs();
            fresh.push((main, s));
        }
        let n = fresh.len().max(1) as f64;
        println!(
            "  building: {} new decks score {:.1}% on average, forecasts off by {:.1}, {:.0}s",
            fresh.len(),
            100.0 * fresh.iter().map(|f| f.1.mean()).sum::<f64>() / n,
            100.0 * off / n,
            started.elapsed().as_secs_f64()
        );
        for (main, s) in fresh {
            self.archive.add(main, s);
        }
        Ok(())
    }

    /// The mean score of decks `net` builds from nothing: its own choice,
    /// then varied ones. The same `seed` gives two networks the same
    /// draws and games, deck by deck.
    fn built(&self, net: &Net, player: &Net, seed: u64) -> Result<Vec<f64>, String> {
        (0..self.b.gate_decks)
            .map(|i| {
                let mut rng = ChaCha8Rng::seed_from_u64(seed.wrapping_add(i as u64));
                let temperature = if i == 0 { 0.0 } else { self.b.temperature };
                let main = build(net, &cpu(), &self.b.pool, &[], temperature, &mut rng)?;
                Ok(self.score(player, &main, seed)?.mean())
            })
            .collect()
    }

    /// Whether `candidate` builds better decks than `net`, deck by deck.
    fn gate(&self, candidate: &Net, net: &Net, player: &Net, seed: u64) -> Result<Verdict, String> {
        let (new, old) = (
            self.built(candidate, player, seed)?,
            self.built(net, player, seed)?,
        );
        let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len().max(1) as f64;
        let differences: Vec<f64> = new.iter().zip(&old).map(|(a, b)| a - b).collect();
        let (d, half) = mean_and_half(&differences);
        println!(
            "  gate, building: decks from nothing {:.1}% against {:.1}%: {:+.1} ±{:.1}",
            100.0 * mean(&new),
            100.0 * mean(&old),
            100.0 * d,
            100.0 * half
        );
        Ok(verdict(d, half, 0.0))
    }

    /// Saves the good decks as `deck-<n>.json`, best first.
    fn save_decks(&self, out: &Path) -> Result<(), String> {
        for (i, d) in self.archive.good().iter().enumerate() {
            let name = format!("Training run, deck {}", i + 1);
            let mut deck = self.b.pool.deck(&name, Some("owner"), &d.main);
            deck.notes = Some(
                format!(
                    "ygo train: {:.1}% ±{:.1} over {} games, a deck-out counted as a draw",
                    100.0 * d.score.mean(),
                    100.0 * d.score.half_width(),
                    d.score.games()
                )
                .into(),
            );
            let path = out.join(format!("deck-{}.json", i + 1));
            let text = serde_json::to_string_pretty(&deck).map_err(|e| e.to_string())? + "\n";
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }
}

/// The mean of `x` and half the width of its 95% interval, from how much
/// the values differ; infinitely wide for fewer than two.
fn mean_and_half(x: &[f64]) -> (f64, f64) {
    let n = x.len() as f64;
    let mean = x.iter().sum::<f64>() / n.max(1.0);
    if x.len() < 2 {
        return (mean, f64::INFINITY);
    }
    let variance = x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, 1.96 * (variance / n).sqrt())
}

fn save(net: &Net, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    net.save(path)
}

/// The two decks of self-play game `i` and who goes first: mirror games on
/// the training decks, and with a `workshop` every other game a good built
/// deck against an opponent's.
fn matchup(opts: &TrainOptions, workshop: Option<&Workshop>, i: u32) -> ([DeckList; 2], PlayerId) {
    let mut j = i;
    if let Some(w) = workshop.filter(|w| !w.archive.decks.is_empty()) {
        j = i / 2;
        if i % 2 == 1 {
            let good = w.archive.good();
            let (n, m) = (good.len() as u32, w.opponents.len() as u32);
            let mine = w.b.pool.list(&good[(j % n) as usize].main);
            let theirs = w.opponents[(j / n % m) as usize].clone();
            return ([mine, theirs], PlayerId((j / (n * m) % 2) as u8));
        }
    }
    let n = opts.decks.len() as u32;
    let deck = DeckList::from(&opts.decks[(j % n) as usize]);
    ([deck.clone(), deck], PlayerId((j / n % 2) as u8))
}

/// Plays `games` self-play games with `net`, worker `w` playing games
/// w, w + threads, ...
fn self_play(
    bots: &Bots,
    net: &Net,
    opts: &TrainOptions,
    workshop: Option<&Workshop>,
    generation: usize,
) -> Result<Vec<SelfPlayGame>, String> {
    let play = |i: u32| -> Result<SelfPlayGame, String> {
        let (decks, first) = matchup(opts, workshop, i);
        let seed = opts
            .seed
            .wrapping_add(generation as u64 * 1_000_000)
            .wrapping_add(u64::from(i));
        let mut setup = GameSetup::new(decks, seed);
        setup.first_player = Some(first);
        selfplay::play(
            bots.shared.clone(),
            &setup,
            net,
            &opts.search,
            opts.explore_turns,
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

/// The candidate alone against the best alone, the games split over the
/// decks.
pub fn gate(
    bots: &Bots,
    candidate: &Path,
    best: &Path,
    decks: &[Deck],
    games: u32,
    seed: u64,
    threads: usize,
) -> Result<Gate, String> {
    let (a, b) = (
        format!("neural:{}", candidate.display()),
        format!("neural:{}", best.display()),
    );
    let per_deck = games.div_ceil(decks.len() as u32);
    let (mut won, mut drawn, mut total) = (0u32, 0u32, 0u32);
    for (i, deck) in decks.iter().enumerate() {
        let tally = sim::run(
            bots,
            &SimOptions {
                deck_a: deck,
                deck_b: deck,
                bot_a: &a,
                bot_b: &b,
                games: per_deck,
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

/// The number after `prefix` in the names of the files in `out`, like
/// `gen-<n>.bpk`, in order.
fn numbered(out: &Path, prefix: &str, suffix: &str) -> Vec<(usize, PathBuf)> {
    let mut found: Vec<(usize, PathBuf)> = std::fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let n = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
            Some((n.parse().ok()?, e.path()))
        })
        .collect();
    found.sort();
    found
}

/// The decks an earlier run left in `out`, best first.
pub fn saved_decks(out: &Path) -> Vec<PathBuf> {
    let decks = numbered(out, "deck-", ".json");
    decks.into_iter().map(|d| d.1).collect()
}

/// Trains from `net` and returns the network of the end. `player` is the
/// one that scores decks and that a candidate must beat at playing: `net`
/// itself, or when a run goes on (`ygo train --resume`) its `player.bpk`.
/// Generations count on from the `gen-<g>.bpk` files with `resume`.
pub fn run(
    bots: &Bots,
    net: Net,
    player: Net,
    resume: bool,
    opts: &TrainOptions,
) -> Result<Net, String> {
    let best_path: PathBuf = opts.out.join("best.bpk");
    let player_path: PathBuf = opts.out.join("player.bpk");
    let (mut net, mut player) = (net, player);
    save(&net, &best_path)?;
    save(&player, &player_path)?;
    println!("training on {:?}", opts.train.device);
    let before = match resume {
        true => numbered(opts.out, "gen-", ".bpk").last().map_or(0, |g| g.0),
        false => 0,
    };
    let mut workshop = opts.building.as_ref().map(|b| Workshop {
        bots,
        b,
        opponents: b.opponents.iter().map(DeckList::from).collect(),
        threads: opts.threads,
        archive: Archive::new(b.teach),
    });
    if let Some(w) = &mut workshop {
        for deck in w.b.start {
            let main = DeckList::from(deck).main;
            if main.len() == w.b.pool.size()
                && !w.b.pool.locks_itself(&main)
                && !w.archive.contains(&main)
            {
                let s = w.score(&player, &main, measuring_seed(opts, before, 0))?;
                println!("start deck {:.1}%: {}", 100.0 * s.mean(), deck.name);
                w.archive.add(main, s);
            }
        }
    }
    let mut buffer: VecDeque<Vec<SelfPlayGame>> = VecDeque::new();
    for generation in before + 1..=before + opts.generations {
        let started = std::time::Instant::now();
        let games = self_play(bots, &net, opts, workshop.as_ref(), generation)?;
        let decisions: usize = games.iter().map(|g| g.targets.len()).sum();
        println!(
            "generation {generation}: {} self-play games, {decisions} decisions, {:.0}s",
            games.len(),
            started.elapsed().as_secs_f64()
        );
        buffer.push_back(games);
        while buffer.len() > opts.buffer.max(1) {
            buffer.pop_front();
        }
        if let Some(w) = &mut workshop {
            w.propose(&net, &player, measuring_seed(opts, generation, 1))?;
            w.measure_good(&player, measuring_seed(opts, generation, 2), false)?;
        }
        let all: Vec<&SelfPlayGame> = buffer.iter().flatten().collect();
        let shared = bots.shared.clone();
        let deck_samples = |i: usize, seed: u64| {
            let w = workshop.as_ref().expect("picks come from the workshop");
            w.archive.samples(&w.b.pool, i, w.b.parts, seed)
        };
        let picks = workshop.as_ref().map(|w| Picks {
            decks: w.archive.decks.len(),
            samples_of: &deck_samples,
        });
        let candidate = imitation::train_on(
            net.clone(),
            all.len(),
            &|i| selfplay::samples(all[i], &shared, opts.hard_targets),
            picks.as_ref(),
            &opts.train,
            &mut |e| {
                let picks = match e.pick_loss.is_nan() {
                    true => String::new(),
                    false => format!(", deck picks {:.3}", e.pick_loss),
                };
                println!(
                    "  epoch {}: {} samples, loss {:.3}{picks}, held-out agreement {:.1}% and value error {:.3} ({} decisions), {:.0}s",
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
            &player_path,
            opts.decks,
            opts.gate_games,
            opts.seed.wrapping_add(generation as u64 * 7_919),
            opts.threads,
        )?;
        println!(
            "  gate, playing: candidate {:.1}% ±{:.1} against the best player over {} games",
            100.0 * g.score,
            100.0 * g.half,
            g.games
        );
        let playing = g.verdict();
        let building = match &workshop {
            Some(w) => w.gate(
                &candidate,
                &net,
                &player,
                measuring_seed(opts, generation, 3),
            )?,
            None => Verdict::Same,
        };
        if adopted(playing, building) {
            println!("  promoted (playing {playing:?}, building {building:?})");
            net = candidate;
            save(&net, &best_path)?;
            if playing == Verdict::Better {
                player = net.clone();
                save(&player, &player_path)?;
                if let Some(w) = &mut workshop {
                    w.measure_good(&player, measuring_seed(opts, generation, 4), true)?;
                }
            }
        } else {
            println!("  kept the best (playing {playing:?}, building {building:?})");
        }
        if let Some(w) = &workshop {
            w.save_decks(opts.out)?;
            if let Some(d) = w.archive.decks.first() {
                println!(
                    "  best deck {:.1}% ±{:.1} over {} games: deck-1.json",
                    100.0 * d.score.mean(),
                    100.0 * d.score.half_width(),
                    d.score.games()
                );
            }
        }
        println!("  generation took {:.0}s", started.elapsed().as_secs_f64());
    }
    Ok(net)
}
