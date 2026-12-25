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

#[cfg(feature = "neural")]
use ygo_ai::mcts::{MctsPlayer, MctsSettings};
#[cfg(feature = "neural")]
use ygo_ai::neural::{Judge, NeuralPlayer};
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
    pub network: Option<Judge>,
    /// The shipped search network: what `network-search` plays with.
    #[cfg(feature = "neural")]
    pub search_network: Option<Judge>,
    /// How hard search bots think.
    #[cfg(feature = "neural")]
    pub mcts: MctsSettings,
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
            mcts: MctsSettings::default(),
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

    /// The bot called `name`, its network loaded once for any number of
    /// players.
    pub fn load(&self, name: &str) -> Result<Bot, String> {
        if name == "random" {
            return Ok(Bot::Random);
        }
        #[cfg(feature = "neural")]
        {
            let saved = |path: &str| -> Result<Judge, String> {
                let net = ygo_ai::neural::Net::load(path.as_ref(), &ygo_ai::neural::cpu())?;
                Ok(Judge::from(&net))
            };
            if name == "network" || name == "network-search" {
                let own = match name {
                    "network" => None,
                    _ => self.search_network.clone(),
                };
                let judge = own
                    .or_else(|| self.network.clone())
                    .ok_or_else(|| format!("`{name}`: no network is loaded (--network <file>)"))?;
                return Ok(match name {
                    "network" => Bot::Network(judge),
                    _ => Bot::Search(judge, self.mcts.clone()),
                });
            }
            if let Some(path) = name.strip_prefix("neural:") {
                return Ok(Bot::Network(saved(path)?));
            }
            if let Some(path) = name.strip_prefix("neural-search:") {
                return Ok(Bot::Search(saved(path)?, self.mcts.clone()));
            }
        }
        Err(format!(
            "unknown bot `{name}`; available: {}, neural:<checkpoint>, neural-search:<checkpoint>",
            self.names().join(", ")
        ))
    }

    pub fn make(&self, name: &str, seed: u64) -> Result<Box<dyn Player>, String> {
        Ok(self.load(name)?.player(seed))
    }
}

/// A bot by its name, ready to make players.
pub enum Bot {
    Random,
    /// The network's most likely action.
    #[cfg(feature = "neural")]
    Network(Judge),
    /// The network guiding the search.
    #[cfg(feature = "neural")]
    Search(Judge, MctsSettings),
}

impl Bot {
    pub fn player(&self, seed: u64) -> Box<dyn Player> {
        match self {
            Bot::Random => Box::new(RandomPlayer::new(seed)),
            #[cfg(feature = "neural")]
            Bot::Network(judge) => Box::new(NeuralPlayer::new(judge.clone(), 0.0, seed)),
            #[cfg(feature = "neural")]
            Bot::Search(judge, settings) => Box::new(MctsPlayer::new(
                NeuralPlayer::new(judge.clone(), 0.0, seed),
                settings.clone(),
                seed,
            )),
        }
    }
}
