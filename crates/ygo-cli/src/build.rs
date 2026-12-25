//! `ygo build-deck` (M8, `docs/m8-design.md`): the deck builder's run,
//! played by a bot on both sides, the state written after every round, a
//! Markdown log beside it; and the report: the built decks, their scores on
//! fresh seeds next to their fixed decks', and their opening-hand odds.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ygo_data::{Bundle, CardId, Deck, DeckEntry, Styles};
use ygo_deckbuilder::arena::{Arena, Outcome};
use ygo_deckbuilder::build::{Build, Round, Settings};
use ygo_deckbuilder::mix;
use ygo_deckbuilder::odds::opening_odds;
use ygo_deckbuilder::race::OPPONENT_STRIDE;
use ygo_engine::Shared;

use crate::decks;
use crate::league::{BotArena, same_player};

pub struct RunOptions {
    pub state: PathBuf,
    /// Who plays (`league::player_id`).
    pub player: String,
    /// For a new run: the styles file and the decks directory (its decks
    /// are the gauntlet).
    pub styles: PathBuf,
    pub decks: PathBuf,
    /// The styles to play; all when empty.
    pub only: Vec<String>,
    /// Play until each chosen lane has this many rounds.
    pub rounds: usize,
    /// Stop between rounds once this many minutes have passed.
    pub max_minutes: Option<f64>,
    pub seed: u64,
    pub settings: Settings,
}

/// The decks of `dir`, sorted by file name, each checked as `ygo sim`
/// checks a deck.
fn deck_files(dir: &Path, bundle: &Bundle) -> Result<Vec<Deck>, Box<dyn std::error::Error>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files.iter().map(|p| decks::load_legal(p, bundle)).collect()
}

fn create(bundle: &Bundle, opts: &RunOptions) -> Result<Build, Box<dyn std::error::Error>> {
    let styles = Styles::load(&opts.styles)?;
    styles.validate(&bundle.cards, &opts.decks)?;
    let lanes = styles
        .styles
        .into_iter()
        .map(|s| {
            let deck = decks::load_legal(&opts.decks.join(&s.deck), bundle)?;
            Ok((s, deck))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let gauntlet = deck_files(&opts.decks, bundle)?;
    Ok(Build::new(
        lanes,
        gauntlet,
        opts.settings.clone(),
        opts.seed,
    )?)
}

/// The lanes named in `only` (all when empty); an unknown name is an error.
fn chosen(build: &Build, only: &[String]) -> Result<Vec<usize>, String> {
    if only.is_empty() {
        return Ok((0..build.lanes.len()).collect());
    }
    only.iter()
        .map(|name| {
            build
                .lanes
                .iter()
                .position(|l| l.style.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| {
                    let known: Vec<&str> =
                        build.lanes.iter().map(|l| l.style.name.as_str()).collect();
                    format!(
                        "unknown style {name:?}; the styles are {}",
                        known.join(", ")
                    )
                })
        })
        .collect()
}

fn card_name(bundle: &Bundle, id: CardId) -> String {
    bundle
        .cards
        .get(id)
        .map_or_else(|| id.to_string(), |c| c.name.clone())
}

/// One round in a line.
fn summary(bundle: &Bundle, style: &str, n: usize, r: &Round, secs: Option<f64>) -> String {
    let mut s = format!("{style} round {n}: {} candidates", r.candidates);
    if r.swaps.is_empty() {
        let _ = write!(s, ", skipped");
    } else {
        let swaps: Vec<String> = r
            .swaps
            .iter()
            .map(|w| {
                format!(
                    "{} → {}",
                    card_name(bundle, w.out),
                    card_name(bundle, w.inn)
                )
            })
            .collect();
        let race: Vec<String> = r.race.iter().map(|x| format!("{x:.3}")).collect();
        let _ = write!(s, "; winner: {}; race {}", swaps.join(", "), race.join(" "));
        if let Some(l) = r.looks.last() {
            let _ = write!(
                s,
                "; {} looks, {} paired games: {:+.3} [{:+.3}, {:+.3}]",
                r.looks.len(),
                l.n,
                l.mean,
                l.low,
                l.high
            );
        }
        s.push_str(if r.kept { "; KEPT" } else { "; refused" });
    }
    if let Some(secs) = secs {
        let _ = write!(s, "; {secs:.0} s");
    }
    s
}

/// Starts the state or resumes it, and plays rounds until every chosen
/// lane has `rounds` of them or the time is up.
pub fn run(
    arena: &BotArena,
    bundle: &Bundle,
    opts: RunOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut build = if opts.state.exists() {
        let build = Build::load(&opts.state)?;
        same_player(&opts.state, &build.player, &opts.player)?;
        if build.settings != opts.settings || build.seed != opts.seed {
            return Err(format!(
                "{}: the run's settings and seed are {:?}, seed {}; the flags ask for {:?}, seed {}",
                opts.state.display(),
                build.settings,
                build.seed,
                opts.settings,
                opts.seed
            )
            .into());
        }
        build
    } else {
        if let Some(dir) = opts.state.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut build = create(bundle, &opts)?;
        build.player = opts.player.clone();
        build.save(&opts.state)?;
        build
    };
    let lanes = chosen(&build, &opts.only)?;
    let log = opts.state.with_extension("md");
    let started = Instant::now();
    while let Some(lane) = build.next_lane(&lanes) {
        if build.lanes[lane].rounds.len() >= opts.rounds {
            break;
        }
        if opts
            .max_minutes
            .is_some_and(|m| started.elapsed().as_secs_f64() >= m * 60.0)
        {
            println!("time is up; resume with the same command");
            break;
        }
        let round_start = Instant::now();
        let round = build.run_round(lane, arena, bundle)?.clone();
        build.save(&opts.state)?;
        let l = &build.lanes[lane];
        let line = summary(
            bundle,
            &l.style.name,
            l.rounds.len(),
            &round,
            Some(round_start.elapsed().as_secs_f64()),
        );
        println!("{line}");
        let mut text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = writeln!(text, "- {line}");
        std::fs::write(&log, text).map_err(|e| format!("{}: {e}", log.display()))?;
    }
    Ok(())
}

/// A deck's entries merged by card and sorted by id, for people to read.
fn sorted(entries: &[DeckEntry]) -> Vec<DeckEntry> {
    let mut out: Vec<DeckEntry> = Vec::new();
    let mut all = entries.to_vec();
    all.sort_by_key(|e| e.id);
    for e in all {
        match out.last_mut() {
            Some(last) if last.id == e.id => last.count += e.count,
            _ => out.push(e),
        }
    }
    out
}

/// A file name for a style: lower case, words joined by `_`.
fn slug(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// Mean and 95% half-width of per-game values.
fn interval(values: &[f64]) -> (f64, f64) {
    let n = values.len() as f64;
    if values.len() < 2 {
        return (values.first().copied().unwrap_or(0.0), f64::INFINITY);
    }
    let mean = values.iter().sum::<f64>() / n;
    let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, 1.96 * (var / n).sqrt())
}

fn halves(o: &[Outcome]) -> Vec<f64> {
    o.iter().map(|o| f64::from(o.halves) / 2.0).collect()
}

pub struct ReportOptions {
    pub state: PathBuf,
    pub out: PathBuf,
    pub only: Vec<String>,
    /// Where each style's fixed deck is.
    pub decks: PathBuf,
    /// Games per style against the gauntlet, and again head to head.
    pub games: u32,
}

/// Writes each chosen lane's built deck and its report into `out`: scores
/// on fresh seeds against every gauntlet deck, next to the fixed deck's on
/// the same seeds; the built deck against the fixed one; the odds.
pub fn report(
    arena: &BotArena,
    bundle: &Bundle,
    shared: &Shared,
    opts: ReportOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let build = Build::load(&opts.state)?;
    let lanes = chosen(&build, &opts.only)?;
    std::fs::create_dir_all(&opts.out).map_err(|e| format!("{}: {e}", opts.out.display()))?;
    let hand = bundle.rules.hand.opening_size;
    let per = opts.games.div_ceil(build.gauntlet.len() as u32).max(2);
    for lane in lanes {
        let l = &build.lanes[lane];
        let fixed = decks::load_legal(&opts.decks.join(&l.style.deck), bundle)?;
        let kept = l.rounds.iter().filter(|r| r.kept).count();
        let name = slug(&l.style.name);
        let mut built = l.deck.clone();
        built.name = format!("{} (built)", l.style.name);
        built.played_by = Some("owner".to_string());
        built.main = sorted(&built.main);
        built.extra = sorted(&built.extra);
        built.notes = Some(serde_json::Value::String(format!(
            "Built by ygo build-deck from {} ({} rounds, {} kept, seed {}); report in {name}.md.",
            l.style.deck,
            l.rounds.len(),
            kept,
            build.seed
        )));

        // Fresh seeds: a range no round uses.
        let base = mix(build.seed ^ 0x5EED_0000_2E90 ^ mix(lane as u64));
        let mut md = format!(
            "# {} (built)\n\n{} rounds, {} kept. Fresh seeds from {base}; {per} games per gauntlet deck, \
             the fixed deck ({}) on the same seeds.\n\n\
             | Opponent | Built | Fixed | Built − fixed |\n| --- | --- | --- | --- |\n",
            l.style.name,
            l.rounds.len(),
            kept,
            l.style.deck
        );
        let (mut all_new, mut all_old, mut all_diff) = (Vec::new(), Vec::new(), Vec::new());
        for (j, opponent) in build.gauntlet.iter().enumerate() {
            let seed = base.wrapping_add(j as u64 * OPPONENT_STRIDE);
            let new = halves(&arena.play_each(&l.deck, opponent, per, seed)?);
            let old = halves(&arena.play_each(&fixed, opponent, per, seed)?);
            let diff: Vec<f64> = new.iter().zip(&old).map(|(n, o)| n - o).collect();
            let (a, b, d) = (interval(&new), interval(&old), interval(&diff));
            let _ = writeln!(
                md,
                "| {} | {:.1}% ±{:.1} | {:.1}% ±{:.1} | {:+.1} ±{:.1} |",
                opponent.name,
                a.0 * 100.0,
                a.1 * 100.0,
                b.0 * 100.0,
                b.1 * 100.0,
                d.0 * 100.0,
                d.1 * 100.0
            );
            all_new.extend(new);
            all_old.extend(old);
            all_diff.extend(diff);
        }
        let (a, b, d) = (interval(&all_new), interval(&all_old), interval(&all_diff));
        let _ = writeln!(
            md,
            "| **all ({} games)** | **{:.1}% ±{:.1}** | **{:.1}% ±{:.1}** | **{:+.1} ±{:.1}** |",
            all_new.len(),
            a.0 * 100.0,
            a.1 * 100.0,
            b.0 * 100.0,
            b.1 * 100.0,
            d.0 * 100.0,
            d.1 * 100.0
        );
        let head = arena.play_each(&l.deck, &fixed, opts.games, base ^ 0xF1ED)?;
        let h = interval(&halves(&head));
        let _ = writeln!(
            md,
            "\nHead to head, the built deck against the fixed deck, {} games: **{:.2}% ±{:.2}** \
             (deck-out wins and draws count a half).\n",
            head.len(),
            h.0 * 100.0,
            h.1 * 100.0
        );
        let _ = writeln!(
            md,
            "| Opening hand of {hand} | Built | Fixed |\n| --- | --- | --- |"
        );
        let (on, oo) = (
            opening_odds(&l.deck, shared, hand),
            opening_odds(&fixed, shared, hand),
        );
        for (label, x, y) in [
            (
                "A beater (Level 4 or lower, 1,600+ ATK)",
                on.beater,
                oo.beater,
            ),
            ("No monster", on.no_monster, oo.no_monster),
            (
                "Two or more Tribute monsters",
                on.two_tributes,
                oo.two_tributes,
            ),
        ] {
            let _ = writeln!(md, "| {label} | {:.1}% | {:.1}% |", x * 100.0, y * 100.0);
        }
        let _ = writeln!(md, "\n## Rounds\n");
        for (i, r) in l.rounds.iter().enumerate() {
            let _ = writeln!(md, "- {}", summary(bundle, &l.style.name, i + 1, r, None));
        }
        let changes = changes(bundle, &fixed, &built);
        let _ = writeln!(md, "\n## Changes from the fixed deck\n\n{changes}");

        let deck_path = opts.out.join(format!("{name}.json"));
        let text = serde_json::to_string_pretty(&built).map_err(|e| e.to_string())? + "\n";
        std::fs::write(&deck_path, text).map_err(|e| format!("{}: {e}", deck_path.display()))?;
        let md_path = opts.out.join(format!("{name}.md"));
        std::fs::write(&md_path, &md).map_err(|e| format!("{}: {e}", md_path.display()))?;
        println!(
            "{}: built {:.1}% ±{:.1}, fixed {:.1}% ±{:.1} against the gauntlet ({:+.1} ±{:.1}); head to head {:.2}% ±{:.2}; wrote {}",
            l.style.name,
            a.0 * 100.0,
            a.1 * 100.0,
            b.0 * 100.0,
            b.1 * 100.0,
            d.0 * 100.0,
            d.1 * 100.0,
            h.0 * 100.0,
            h.1 * 100.0,
            deck_path.display()
        );
    }
    Ok(())
}

/// The cards added and removed, by copies.
fn changes(bundle: &Bundle, old: &Deck, new: &Deck) -> String {
    let (a, b) = (old.copies(), new.copies());
    let mut lines = Vec::new();
    for id in a
        .keys()
        .chain(b.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let (x, y) = (
            a.get(id).copied().unwrap_or(0),
            b.get(id).copied().unwrap_or(0),
        );
        if x != y {
            lines.push(format!("- {}: {x} → {y}", card_name(bundle, *id)));
        }
    }
    if lines.is_empty() {
        "None.".to_string()
    } else {
        lines.join("\n")
    }
}
