//! The deck builder (M8, `docs/m8-plan.md`, `docs/m8-design.md`,
//! `docs/adr/0002-deck-builder-search.md`): searches each style for a
//! stronger deck under the ban list, the deck rules and the style's rule,
//! keeping a swap only when games on fresh seeds show it is better.
//!
//! It decides which games to play and what they mean, but plays none
//! itself: games come from an [`arena::Arena`], so tests use the random bot
//! and the CLI the shipped network. The league (`ygo-train`) shares the
//! arena and the mutations.

pub mod arena;
pub mod odds;
pub mod race;
pub mod slots;
pub mod test;
