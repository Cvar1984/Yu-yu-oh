//! What the first cards of a deck hold: a deck that wins but often opens
//! without a monster to summon annoys its player (handoff: report
//! consistency next to every win rate).

use ygo_ai::meaning;
use ygo_data::CardId;
use ygo_engine::CardStats;

use crate::pool::Pool;

/// Chances, 0 to 1. Six cards are the opening hand and one draw, ten
/// about turn five of the deck's player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Odds {
    /// No monster in six cards that can be summoned without a Tribute.
    pub no_monster: f64,
    /// Such a monster with 1600 ATK or more in six cards.
    pub attacker: f64,
    /// In ten cards, one that destroys or takes a card the
    /// opponent may control.
    pub removal: f64,
    /// In ten cards, a Spell or Trap that raises ATK.
    pub boost: f64,
}

/// The chance that `drawn` of `size` cards hold none of `wanted`.
fn none(size: usize, wanted: usize, drawn: usize) -> f64 {
    (0..drawn.min(size))
        .map(|i| (size - i).saturating_sub(wanted) as f64 / (size - i) as f64)
        .product()
}

pub fn odds(pool: &Pool, main: &[CardId]) -> Odds {
    let shared = &pool.shared;
    let count = |wanted: &dyn Fn(&CardStats) -> bool| {
        main.iter()
            .filter_map(|&c| shared.pool.index_of(c))
            .filter(|&i| wanted(shared.pool.get(i)))
            .count()
    };
    let summonable = |c: &CardStats| {
        let script = shared.pool.index_of(c.id).and_then(|i| shared.script(i));
        c.is_monster() && c.level <= 4 && c.can_normal_summon(script)
    };
    // What the text says the card does; a Normal Monster's says nothing.
    let does = |c: &CardStats, what: &[&str]| {
        let read = meaning::meaning(&c.text);
        c.kind != ygo_data::CardKind::Normal
            && (0..meaning::MEANING_F)
                .any(|i| read[i] > 0.0 && what.contains(&meaning::name(i).as_str()))
    };
    let removes = |c: &CardStats| {
        does(
            c,
            &[
                "destroy monster: opponent",
                "destroy monster: either",
                "destroy card: opponent",
                "destroy card: either",
                "take control: opponent",
            ],
        )
    };
    let boosts = |c: &CardStats| !c.is_monster() && does(c, &["ATK change"]);
    let n = main.len();
    Odds {
        no_monster: none(n, count(&summonable), 6),
        attacker: 1.0 - none(n, count(&|c| summonable(c) && c.atk >= 1600), 6),
        removal: 1.0 - none(n, count(&removes), 10),
        boost: 1.0 - none(n, count(&boosts), 10),
    }
}
