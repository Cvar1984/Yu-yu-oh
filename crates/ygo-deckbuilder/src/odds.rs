//! Opening-hand odds, counted exactly (hypergeometric), from card stats and
//! script tags only: no hand-made card lists.

use ygo_data::Deck;
use ygo_engine::Shared;

/// The least ATK of a beater.
pub const BEATER_ATK: i32 = 1600;
/// The highest Level summoned without a Tribute.
pub const NO_TRIBUTE_LEVEL: u8 = 4;

/// The chances for an opening hand of the Main Deck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Odds {
    /// At least one Normal-Summonable monster of Level 4 or lower with
    /// 1,600 or more ATK.
    pub beater: f64,
    /// No monster at all.
    pub no_monster: f64,
    /// Two or more Normal-Summonable monsters that need Tributes.
    pub two_tributes: f64,
}

/// How many of the Main Deck's cards fall in each group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub cards: u64,
    pub monsters: u64,
    pub beaters: u64,
    pub tributes: u64,
}

/// The groups of `deck`'s Main Deck. A card the pool does not know counts
/// only as a card.
pub fn counts(deck: &Deck, shared: &Shared) -> Counts {
    let mut c = Counts::default();
    for e in &deck.main {
        let n = e.count as u64;
        c.cards += n;
        let Some(index) = shared.pool.index_of(e.id) else {
            continue;
        };
        let s = shared.pool.get(index);
        if !s.is_monster() {
            continue;
        }
        c.monsters += n;
        if s.can_normal_summon(shared.script(index)) {
            if s.level > NO_TRIBUTE_LEVEL {
                c.tributes += n;
            } else if s.atk >= BEATER_ATK {
                c.beaters += n;
            }
        }
    }
    c
}

/// The odds for a hand of `hand` cards.
pub fn opening_odds(deck: &Deck, shared: &Shared, hand: usize) -> Odds {
    let c = counts(deck, shared);
    let h = hand as u64;
    let all = choose(c.cards, h);
    let none_of = |k: u64| choose(c.cards - k, h) / all;
    let one_of = |k: u64| k as f64 * choose(c.cards - k, h.saturating_sub(1)) / all;
    Odds {
        beater: 1.0 - none_of(c.beaters),
        no_monster: none_of(c.monsters),
        two_tributes: if h == 0 {
            0.0
        } else {
            1.0 - none_of(c.tributes) - one_of(c.tributes)
        },
    }
}

/// n choose k, 0 when k > n.
fn choose(n: u64, k: u64) -> f64 {
    if k > n {
        return 0.0;
    }
    let k = k.min(n - k);
    (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}
