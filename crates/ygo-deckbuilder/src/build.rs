//! The network fills a deck one card at a time: each pick is a decision
//! (`encode_pick`) with the cards that may come next as its options.

use rand_chacha::ChaCha8Rng;
use ygo_ai::encode::encode_pick;
use ygo_ai::neural::{Device, Net, pick};
use ygo_data::CardId;

use crate::pool::Pool;

/// Adds cards to `start` until the deck is full: the network's likeliest
/// card each time, or with a `temperature` above 0 one drawn from its
/// policy, so that decks differ.
pub fn build(
    net: &Net,
    device: &Device,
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
                "only {} cards fit the collection and the ban list; a deck needs {}",
                main.len(),
                pool.size()
            ));
        }
        let (logits, _) = net.judge(encode_pick(&pool.shared, &main, &options), device);
        main.push(options[pick(&logits, temperature, rng)]);
    }
    Ok(main)
}

/// The score the network expects of the deck `main`, 0 to 1 (what
/// `score::Score::mean` measures).
pub fn forecast(net: &Net, device: &Device, pool: &Pool, main: &[CardId]) -> f64 {
    let (_, value) = net.judge(encode_pick(&pool.shared, main, &[]), device);
    (f64::from(value) + 1.0) / 2.0
}
