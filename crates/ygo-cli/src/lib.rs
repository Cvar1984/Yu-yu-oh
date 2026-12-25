//! The `ygo` command line: the terminal screens, simulation and replay. The
//! play session, card text, bots and deck checks come from `ygo-play`.
//! `main.rs` only parses arguments and calls into these modules.

pub use ygo_play::{bots, decks, describe, session};

pub mod build;
pub mod league;
pub mod pick_deck;
pub mod play;
pub mod replay;
pub mod sim;
pub mod train;
pub mod tui;
