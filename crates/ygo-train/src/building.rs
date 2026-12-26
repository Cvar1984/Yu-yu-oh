//! Learning to build decks (`docs/one-model-plan.md`). A scored deck
//! teaches the network two things: how a deck like it does (the value, at
//! every stage of building it), and for a good deck, which cards to pick.
//! A deck has no order, so from any part of a good deck the target is
//! every card still missing, by copies. New decks to score come from the
//! network finishing part of a good one (`propose`), so it searches near
//! what works and still starts from nothing at times.

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use ygo_ai::encode::encode_pick;
use ygo_ai::neural::Judge;
use ygo_data::CardId;
use ygo_deckbuilder::picks::build::build;
use ygo_deckbuilder::picks::pool::Pool;
use ygo_deckbuilder::picks::score::Score;

use crate::imitation::Sample;

/// A deck and what it scored so far.
#[derive(Debug, Clone)]
pub struct Scored {
    pub main: Vec<CardId>,
    pub score: Score,
}

/// Every deck scored, best first. The first `teach` teach the picks and
/// are the ones new decks start from.
#[derive(Debug, Clone, Default)]
pub struct Archive {
    pub decks: Vec<Scored>,
    pub teach: usize,
}

impl Archive {
    pub fn new(teach: usize) -> Self {
        Self {
            decks: Vec::new(),
            teach,
        }
    }

    /// Whether these cards, in any order, are here already.
    pub fn contains(&self, main: &[CardId]) -> bool {
        let mut main = main.to_vec();
        main.sort_unstable();
        self.decks.iter().any(|d| d.main == main)
    }

    pub fn add(&mut self, mut main: Vec<CardId>, score: Score) {
        main.sort_unstable();
        self.decks.push(Scored { main, score });
        self.sort();
    }

    /// Best first; call it after changing a score.
    pub fn sort(&mut self) {
        self.decks
            .sort_by(|a, b| b.score.mean().total_cmp(&a.score.mean()));
    }

    pub fn good(&self) -> &[Scored] {
        &self.decks[..self.decks.len().min(self.teach)]
    }

    /// The samples of deck `i` for `imitation::Picks`.
    pub fn samples(&self, pool: &Pool, i: usize, parts: usize, seed: u64) -> Vec<Sample> {
        let d = &self.decks[i];
        samples(pool, &d.main, d.score.mean(), i < self.teach, parts, seed)
    }
}

fn shuffle(cards: &mut [CardId], rng: &mut ChaCha8Rng) {
    for i in (1..cards.len()).rev() {
        cards.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
    }
}

/// The samples of the deck `main`, whose score was `score` (0 to 1): the
/// full deck, and `parts` parts of it in a random order, their sizes
/// spread over the deck. With `teach` the policy target is the cards still
/// missing; without, the sample trains the forecast alone.
///
/// Written out in full a sample is large, about 2 MB with every card to
/// pick from: it goes into `imitation::Picks`, not among the games.
pub fn samples(
    pool: &Pool,
    main: &[CardId],
    score: f64,
    teach: bool,
    parts: usize,
    seed: u64,
) -> Vec<Sample> {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let value = (2.0 * score - 1.0) as f32;
    let mut out = vec![Sample {
        decision: encode_pick(&pool.shared, main, &[]),
        action: 0,
        policy: Vec::new(),
        value,
    }];
    for part in 0..parts {
        let mut order = main.to_vec();
        shuffle(&mut order, &mut rng);
        // One size from each of `parts` equal stretches.
        let (from, to) = (part * main.len() / parts, (part + 1) * main.len() / parts);
        let size = from + (rng.next_u64() % (to - from).max(1) as u64) as usize;
        let (picked, missing) = order.split_at(size);
        let options = pool.options(picked);
        let mut policy: Vec<f32> = options
            .iter()
            .map(|o| missing.iter().filter(|m| *m == o).count() as f32)
            .collect();
        let total: f32 = policy.iter().sum();
        for p in &mut policy {
            // A part may hold a lock card and not yet the monsters that
            // make it fit; then none of the rest may come next.
            *p = if teach && total > 0.0 {
                *p / total
            } else {
                0.0
            };
        }
        let action = (0..policy.len())
            .max_by(|&a, &b| policy[a].total_cmp(&policy[b]))
            .unwrap_or(0);
        out.push(Sample {
            decision: encode_pick(&pool.shared, picked, &options),
            action,
            policy,
            value,
        });
    }
    out
}

/// A new deck to score: a random part of one of the `good` decks (from
/// none of it to all but one card), finished by the network with
/// `temperature`.
pub fn propose(
    judge: &mut Judge,
    pool: &Pool,
    good: &[Scored],
    temperature: f32,
    rng: &mut ChaCha8Rng,
) -> Result<Vec<CardId>, String> {
    let mut start = Vec::new();
    if !good.is_empty() {
        start = good[(rng.next_u64() % good.len() as u64) as usize]
            .main
            .clone();
        shuffle(&mut start, rng);
        start.truncate((rng.next_u64() % pool.size() as u64) as usize);
        if pool.locks_itself(&start) {
            start.clear();
        }
    }
    build(judge, pool, &start, temperature, rng)
}
