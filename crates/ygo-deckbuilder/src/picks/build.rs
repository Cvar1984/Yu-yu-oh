//! The network fills a deck one card at a time: each pick is a decision
//! (`encode_pick`) with the cards that may come next as its options.

use rand_chacha::ChaCha8Rng;
use rand_core::Rng;
use ygo_ai::encode::encode_pick;
use ygo_ai::neural::{Judge, pick};
use ygo_data::CardId;

use crate::picks::pool::Pool;

/// Adds cards to `start` until the deck is full: the network's likeliest
/// card each time, or with a `temperature` above 0 one drawn from its
/// policy, so that decks differ.
pub fn build(
    judge: &mut Judge,
    pool: &Pool,
    start: &[CardId],
    temperature: f32,
    rng: &mut ChaCha8Rng,
) -> Result<Vec<CardId>, String> {
    let mut main = start.to_vec();
    while main.len() < pool.size() {
        let options = pool.options(&main);
        if options.is_empty() {
            return Err(format!(
                "only {} cards may go in; a deck needs {}",
                main.len(),
                pool.size()
            ));
        }
        let (logits, _) = judge.judge(&encode_pick(&pool.shared, &main, &options), &pool.shared);
        main.push(options[pick(&logits, temperature, rng)]);
    }
    Ok(main)
}

/// A deck around `core` random cards, each in every copy that may go in,
/// the rest drawn from the network's policy: decks to train on that differ
/// as a player's do, but hold together.
pub fn build_around(
    judge: &mut Judge,
    pool: &Pool,
    core: usize,
    rng: &mut ChaCha8Rng,
) -> Result<Vec<CardId>, String> {
    let mut main = Vec::new();
    for _ in 0..core {
        let mut options = pool.options(&main);
        options.retain(|c| !main.contains(c));
        if options.is_empty() {
            break;
        }
        let card = options[(rng.next_u64() % options.len() as u64) as usize];
        while pool.options(&main).contains(&card) {
            main.push(card);
        }
    }
    build(judge, pool, &main, 1.0, rng)
}

/// The score the network expects of the deck `main`, 0 to 1 (what
/// `score::Score::mean` measures).
pub fn forecast(judge: &mut Judge, pool: &Pool, main: &[CardId]) -> f64 {
    let (_, value) = judge.judge(&encode_pick(&pool.shared, main, &[]), &pool.shared);
    (f64::from(value) + 1.0) / 2.0
}
