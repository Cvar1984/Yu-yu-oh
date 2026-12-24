//! Deck building by the network that also plays (`docs/one-model-plan.md`).
//!
//! - `pool`: the cards a deck may take: the collection, the ban list and
//!   the deck rules;
//! - `build`: the network fills a deck one card at a time and forecasts
//!   how it will do;
//! - `score`: how it does, by matches against other decks;
//! - `odds`: what its opening hands hold, to report beside a score.

pub mod build;
pub mod odds;
pub mod pool;
pub mod score;
