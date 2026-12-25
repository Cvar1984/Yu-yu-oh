//! Totals and scores from outcomes.

use ygo_data::Deck;
use ygo_deckbuilder::arena::{Arena, Outcome, score, tally};

/// Deck A wins game 0, draws game 1 and loses game 2, over and over.
struct Fixed;

impl Arena for Fixed {
    fn play_each(&self, _: &Deck, _: &Deck, games: u32, _: u64) -> Result<Vec<Outcome>, String> {
        Ok((0..games)
            .map(|i| Outcome {
                a_first: i % 2 == 0,
                halves: [2, 1, 0][i as usize % 3],
            })
            .collect())
    }
}

#[test]
fn play_totals_the_outcomes_by_who_went_first() {
    let deck: Deck = serde_json::from_str(r#"{"schema_version":1,"name":"x"}"#).unwrap();
    // Games 0..6: A first in 0, 2, 4 (win, loss, draw); B first in 1, 3, 5
    // (draw, win, loss).
    let r = Fixed.play(&deck, &deck, 6, 0).unwrap();
    assert_eq!(r, [[1, 1, 1], [1, 1, 1]]);
    assert_eq!(r, tally(&Fixed.play_each(&deck, &deck, 6, 0).unwrap()));
    assert_eq!(score(&r), 0.5);
    assert_eq!(score(&[[3, 0, 0], [0, 0, 1]]), 3.5 / 4.0);
    assert_eq!(score(&[[0; 3]; 2]), 0.5, "no games: even");
}
