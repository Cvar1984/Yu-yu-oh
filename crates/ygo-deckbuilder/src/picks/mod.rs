//! Deck building by the network that also plays (`docs/one-model-plan.md`):
//! it picks a deck card by card, where the rest of this crate improves a
//! deck by swaps and games.
//!
//! - `pool`: the cards a deck may take: the ban list, the deck rules and,
//!   when given, a collection;
//! - `build`: the network fills a deck one card at a time and forecasts
//!   how it will do;
//! - `score`: how it does, by matches against other decks;
//! - `odds`: what its opening hands hold, to report beside a score.

pub mod build;
pub mod odds;
pub mod pool;
pub mod score;
