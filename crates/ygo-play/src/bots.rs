//! Builds players from their names on the command line: `random`, and with
//! the `neural` feature the trained network, alone or guiding a search.
//!
//! - `network`: the shipped network (`data/networks/best.bpk`), playing its
//!   most likely action; the default opponent.
//! - `network-search`: the shipped search network
//!   (`data/networks/search.bpk`, else the same network) guiding the search
//!   (`ygo_ai::mcts`): stronger, slower. Self-play can make a network a
//!   better guide for the search and a worse player alone, so each bot
//!   ships its own (owner, 2026-12-21).
//! - `neural:<checkpoint>`, `neural-search:<checkpoint>`: the same with
//!   another saved network.

use std::sync::Arc;

use ygo_ai::{Player, RandomPlayer};
use ygo_data::{Bundle, CardDb};
use ygo_engine::Shared;

/// The opponent when none is named: the trained network (owner,
/// 2026-11-25: the network replaces the heuristic and search bots).
pub const DEFAULT_BOT: &str = "network";

#[derive(Clone)]
pub struct Bots {
    pub shared: Arc<Shared>,
    pub cards: Arc<CardDb>,
    /// The shipped network: what `network` plays with, and
    /// `network-search` when no search network is loaded.
    #[cfg(feature = "neural")]
    pub network: Option<ygo_ai::neural::Net>,
    /// The shipped search network: what `network-search` plays with.
    #[cfg(feature = "neural")]
    pub search_network: Option<ygo_ai::neural::Net>,
    /// How hard search bots think.
    #[cfg(feature = "neural")]
    pub mcts: ygo_ai::mcts::MctsSettings,
}

impl Bots {
    pub fn new(bundle: &Bundle) -> Self {
        Self {
            shared: Arc::new(Shared::new(
                bundle.rules.clone(),
                &bundle.cards,
                ygo_cards::registry(),
            )),
            cards: Arc::new(bundle.cards.clone()),
            #[cfg(feature = "neural")]
            network: None,
            #[cfg(feature = "neural")]
            search_network: None,
            #[cfg(feature = "neural")]
            mcts: ygo_ai::mcts::MctsSettings::default(),
        }
    }

    /// The bots to offer a player.
    pub fn names(&self) -> Vec<String> {
        let mut names = vec!["random".to_string()];
        #[cfg(feature = "neural")]
        if self.network.is_some() {
            names.splice(0..0, ["network".to_string(), "network-search".to_string()]);
        }
        names
    }

    pub fn make(&self, name: &str, seed: u64) -> Result<Box<dyn Player>, String> {
        if name == "random" {
            return Ok(Box::new(RandomPlayer::new(seed)));
        }
        #[cfg(feature = "neural")]
        {
            use std::path::Path;
            use ygo_ai::mcts::MctsPlayer;
            use ygo_ai::neural::{Net, NeuralPlayer, cpu};
            let (net, search) = match name {
                "network" | "network-search" => {
                    let search = name == "network-search";
                    let net = search
                        .then(|| self.search_network.clone())
                        .flatten()
                        .or_else(|| self.network.clone())
                        .ok_or_else(|| {
                            format!("`{name}`: no network is loaded (--network <file>)")
                        })?;
                    (Some(net), search)
                }
                _ => (None, false),
            };
            if let Some(net) = net {
                let judge = NeuralPlayer::new(net, cpu(), 0.0, seed);
                return Ok(if search {
                    Box::new(MctsPlayer::new(judge, self.mcts.clone(), seed))
                } else {
                    Box::new(judge)
                });
            }
            // A saved network, playing its most likely action.
            if let Some(path) = name.strip_prefix("neural:") {
                let net = Net::load(Path::new(path), &cpu())?;
                return Ok(Box::new(NeuralPlayer::new(net, cpu(), 0.0, seed)));
            }
            // A saved network guiding the search.
            if let Some(path) = name.strip_prefix("neural-search:") {
                let net = Net::load(Path::new(path), &cpu())?;
                let judge = NeuralPlayer::new(net, cpu(), 0.0, seed);
                return Ok(Box::new(MctsPlayer::new(judge, self.mcts.clone(), seed)));
            }
        }
        Err(format!(
            "unknown bot `{name}`; available: {}, neural:<checkpoint>, neural-search:<checkpoint>",
            self.names().join(", ")
        ))
    }
}
