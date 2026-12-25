//! Games between two decks, from whoever plays them.

use ygo_data::Deck;

/// Results of games between two decks, indexed by who went first (0: the
/// first deck), then [first deck wins, second deck wins, halves]. A draw
/// or a win by deck-out counts a half (owner, 2026-11-22: a deck should win
/// by playing).
pub type Results = [[u32; 3]; 2];

/// One game between deck A and deck B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// Whether deck A went first.
    pub a_first: bool,
    /// Deck A's score in halves: 2 a win, 1 a draw or a deck-out win
    /// (either side's), 0 a loss.
    pub halves: u8,
}

/// Plays games between two decks.
pub trait Arena {
    /// Plays `games` games of deck `a` against deck `b`: game `i` uses seed
    /// `seed + i` and `a` goes first in the even-numbered ones. One outcome
    /// per game, in game order, whatever the number of threads.
    fn play_each(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Vec<Outcome>, String>;

    /// The same games, totalled.
    fn play(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Results, String> {
        self.play_each(a, b, games, seed).map(|o| tally(&o))
    }
}

/// Outcomes totalled by who went first.
pub fn tally(outcomes: &[Outcome]) -> Results {
    let mut r: Results = [[0; 3]; 2];
    for o in outcomes {
        let slot = match o.halves {
            2 => 0,
            0 => 1,
            _ => 2,
        };
        r[usize::from(!o.a_first)][slot] += 1;
    }
    r
}

/// The first deck's score: wins count 1, halves a half.
pub fn score(r: &Results) -> f64 {
    let n: u32 = r.iter().flatten().sum();
    let won = f64::from(r[0][0] + r[1][0]) + f64::from(r[0][2] + r[1][2]) / 2.0;
    if n == 0 { 0.5 } else { won / f64::from(n) }
}
