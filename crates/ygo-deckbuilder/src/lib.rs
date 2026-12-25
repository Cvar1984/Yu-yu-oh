//! The deck builder (M8, `docs/m8-plan.md`, `docs/m8-design.md`,
//! `docs/adr/0002-deck-builder-search.md`): searches each style for a
//! stronger deck under the ban list, the deck rules and the style's rule,
//! keeping a swap only when games on fresh seeds show it is better.
//!
//! It decides which games to play and what they mean, but plays none
//! itself: games come from an [`arena::Arena`], so tests use the random bot
//! and the CLI the shipped network. The league (`ygo-train`) shares the
//! arena and the mutations.
//!
//! `picks` is the other way to a deck: the network picks it card by card.

pub mod arena;
pub mod build;
pub mod odds;
pub mod picks;
pub mod race;
pub mod slots;
pub mod test;

/// SplitMix64: seeds from seeds (the league's and the build's).
pub fn mix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
