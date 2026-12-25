//! `ygo pick-deck`: the network builds a deck (`ygo_deckbuilder::picks`).
//! It fills several decks, forecasts each and plays
//! each against the opponents on the same seeds; the best is measured
//! again on games it was not chosen by, and saved with its results.

use std::path::Path;
use std::sync::Arc;

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_ai::neural::{Judge, Net};
use ygo_data::{Bundle, CardId, Collection, Deck, check_deck};
use ygo_deckbuilder::picks::build::{build, forecast};
use ygo_deckbuilder::picks::odds::odds;
use ygo_deckbuilder::picks::pool::Pool;
use ygo_deckbuilder::picks::score::{Score, score};
use ygo_engine::{DeckList, Shared};

use crate::decks;

pub struct BuildOptions<'a> {
    /// Only these cards and copies; every card without one.
    pub collection: Option<&'a Collection>,
    pub played_by: &'a str,
    pub out: &'a Path,
    pub name: &'a str,
    pub opponents: &'a [Deck],
    pub tries: usize,
    pub temperature: f32,
    /// Per opponent and deck built.
    pub games: u32,
    pub seed: u64,
    pub threads: usize,
}

/// Seeds of the last measurement lie this far from those that chose the
/// deck.
const FRESH: u64 = 1_000_000_000;

/// Every deck in `dir`, by file name: the opponents when none are named.
pub fn opponents(dir: &Path, bundle: &Bundle) -> Result<Vec<Deck>, Box<dyn std::error::Error>> {
    let mut paths = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.retain(|p| p.extension().is_some_and(|e| e == "json"));
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        found.push(decks::load_legal(&path, bundle)?);
    }
    Ok(found)
}

fn percent(s: &Score) -> String {
    format!("{:.1}% ±{:.1}", 100.0 * s.mean(), 100.0 * s.half_width())
}

/// `picker` builds and forecasts, `player` plays both sides of the matches.
/// Builds, measures and saves; returns the deck and its last measurement.
pub fn run(
    bundle: &Bundle,
    shared: Arc<Shared>,
    picker: &Net,
    player: &Judge,
    opts: &BuildOptions,
) -> Result<(Deck, Score), Box<dyn std::error::Error>> {
    if opts.opponents.is_empty() || opts.games == 0 || opts.tries == 0 {
        return Err("a deck is chosen by its games: give opponents, --games and --tries".into());
    }
    let mut judge = Judge::from(picker);
    let pool = Pool::new(bundle, shared.clone(), opts.collection);
    let mut rng = ChaCha8Rng::seed_from_u64(opts.seed);
    let mut built: Vec<Vec<CardId>> = Vec::new();
    for i in 0..opts.tries {
        // The first is the network's own choice.
        let temperature = if i == 0 { 0.0 } else { opts.temperature };
        let mut main = build(&mut judge, &pool, &[], temperature, &mut rng)?;
        main.sort_unstable();
        if !built.contains(&main) {
            built.push(main);
        }
    }
    let opponents: Vec<DeckList> = opts.opponents.iter().map(DeckList::from).collect();
    let measure = |main: &[CardId], games: u32, seed: u64| {
        let list = pool.list(main);
        score(
            &shared,
            player,
            &list,
            &opponents,
            games,
            seed,
            opts.threads,
        )
    };
    let mut best: Option<(f64, usize)> = None;
    for (i, main) in built.iter().enumerate() {
        let s = measure(main, opts.games, opts.seed)?;
        println!(
            "deck {}: forecast {:.1}%, played {} over {} games",
            i + 1,
            100.0 * forecast(&mut judge, &pool, main),
            percent(&s),
            s.games()
        );
        if best.is_none_or(|(mean, _)| s.mean() > mean) {
            best = Some((s.mean(), i));
        }
    }
    let (_, chosen) = best.expect("at least one deck was built");
    let main = &built[chosen];
    // The best of several is partly luck: only new games measure it.
    let last = measure(main, 5 * opts.games, opts.seed.wrapping_add(FRESH))?;
    let mut deck = pool.deck(opts.name, Some(opts.played_by), main);
    let o = odds(&pool, main);
    let mut notes = vec![format!(
        "Built by the network (ygo pick-deck); {} on {} new games, a deck-out counted as a draw",
        percent(&last),
        last.games()
    )];
    println!("\nbest: deck {}, {}", chosen + 1, notes[0]);
    for (opponent, [first, second]) in opts.opponents.iter().zip(&last.against) {
        let share = |s: &(u32, u32)| 50.0 * f64::from(s.0) / f64::from(s.1.max(1));
        let line = format!(
            "against {}: {:.1}% going first, {:.1}% second",
            opponent.name,
            share(first),
            share(second)
        );
        println!("  {line}");
        notes.push(line);
    }
    let line = format!(
        "opening six cards: {:.1}% no monster to summon, {:.1}% a 1600+ ATK one; \
         first ten: {:.1}% removal, {:.1}% an ATK boost",
        100.0 * o.no_monster,
        100.0 * o.attacker,
        100.0 * o.removal,
        100.0 * o.boost
    );
    println!("  {line}\n");
    notes.push(line);
    deck.notes = Some(notes.join(". ").into());
    for e in deck.main.iter().chain(&deck.extra) {
        println!("  {} {}", e.count, e.name.as_deref().unwrap_or("?"));
    }
    let problems = check_deck(
        &deck,
        &bundle.cards,
        &bundle.banlist,
        &bundle.rules,
        opts.collection,
    );
    if let Some(p) = problems.first() {
        return Err(format!("the builder made an illegal deck: {p}").into());
    }
    let text = serde_json::to_string_pretty(&deck)? + "\n";
    std::fs::write(opts.out, text).map_err(|e| format!("{}: {e}", opts.out.display()))?;
    println!("\nsaved to {}", opts.out.display());
    Ok((deck, last))
}
