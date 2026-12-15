//! The race returns the best candidate, on paired seeds.

use std::cell::RefCell;
use ygo_data::Deck;
use ygo_deckbuilder::arena::{Arena, Outcome};
use ygo_deckbuilder::race::{OPPONENT_STRIDE, race};

/// A deck named `"<p>"` wins with chance p% against anything, the games
/// spread evenly; every call's seed is recorded.
#[derive(Default)]
struct ByName {
    seeds: RefCell<Vec<(String, String, u64)>>,
}

impl Arena for ByName {
    fn play_each(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Vec<Outcome>, String> {
        self.seeds
            .borrow_mut()
            .push((a.name.clone(), b.name.clone(), seed));
        let p: u32 = a.name.parse().map_err(|_| "a numbered deck")?;
        Ok((0..games)
            .map(|i| Outcome {
                a_first: i % 2 == 0,
                halves: if (i * 100 / games.max(1)) < p { 2 } else { 0 },
            })
            .collect())
    }
}

fn deck(name: &str) -> Deck {
    serde_json::from_str(&format!(r#"{{"schema_version":1,"name":"{name}"}}"#)).unwrap()
}

#[test]
fn the_best_candidate_wins() {
    let arena = ByName::default();
    let candidates: Vec<Deck> = ["40", "70", "55", "60", "20"].map(deck).into();
    let gauntlet = vec![deck("g0"), deck("g1"), deck("g2")];
    let r = race(&arena, &candidates, &gauntlet, [20, 30], 2, [100, 200]).unwrap();
    assert_eq!(r.best, 1);
    assert_eq!(r.first.len(), 5);
    assert_eq!(r.finalists.iter().map(|f| f.0).collect::<Vec<_>>(), [1, 3]);
    assert!((r.finalists[0].1 - 0.7).abs() < 0.04);
    // 5 candidates × 3 opponents, then 2 finalists × 3 opponents.
    let seeds = arena.seeds.borrow();
    assert_eq!(seeds.len(), 15 + 6);
    // Every candidate meets opponent j on the same seed.
    for (k, (_, b, s)) in seeds.iter().enumerate() {
        let j: u64 = b[1..].parse().unwrap();
        let stage = if k < 15 { 100 } else { 200 };
        assert_eq!(*s, stage + j * OPPONENT_STRIDE);
    }
}

#[test]
fn a_tie_goes_to_the_earlier_candidate() {
    let arena = ByName::default();
    let candidates: Vec<Deck> = ["50", "50", "50"].map(deck).into();
    let r = race(&arena, &candidates, &[deck("g0")], [4, 4], 2, [0, 1]).unwrap();
    assert_eq!(r.best, 0);
}

#[test]
fn no_candidates_is_an_error() {
    assert!(race(&ByName::default(), &[], &[deck("g0")], [4, 4], 2, [0, 1]).is_err());
}
