//! How a deck does, by matches: the network plays both sides.

use std::sync::Arc;

use ygo_ai::neural::{Net, NeuralPlayer, cpu};
use ygo_ai::{Player, play_game};
use ygo_engine::{DeckList, GameResult, GameSetup, PlayerId, Shared, WinReason};

/// Results against each opponent, the scored deck going first and second.
/// A game won by Life Points or Exodia counts 1; a deck-out, whoever's,
/// and a draw count half (owner, 2026-11-22: a deck should win by playing,
/// not by decking out).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Score {
    /// Per opponent, [going first, going second]: (half points, games).
    pub against: Vec<[(u32, u32); 2]>,
}

impl Score {
    pub fn games(&self) -> u32 {
        self.against.iter().flatten().map(|s| s.1).sum()
    }

    /// The share of points won, 0 to 1; half without games.
    pub fn mean(&self) -> f64 {
        let half_points: u32 = self.against.iter().flatten().map(|s| s.0).sum();
        match self.games() {
            0 => 0.5,
            n => f64::from(half_points) / 2.0 / f64::from(n),
        }
    }

    /// Half the width of the 95% interval of `mean`.
    pub fn half_width(&self) -> f64 {
        let p = self.mean();
        1.96 * (p * (1.0 - p) / f64::from(self.games().max(1))).sqrt()
    }

    /// Adds the games of `other`, against the same opponents.
    pub fn add(&mut self, other: &Score) {
        self.against.resize(other.against.len(), [(0, 0); 2]);
        for (mine, theirs) in self
            .against
            .iter_mut()
            .flatten()
            .zip(other.against.iter().flatten())
        {
            mine.0 += theirs.0;
            mine.1 += theirs.1;
        }
    }
}

/// Plays `deck` against each of `opponents`, `games` games each, `net`
/// playing its most likely action on both sides. The deck goes first in
/// every other game. Decks scored with the same `seed` meet the same
/// seeds; the result does not depend on `threads`.
pub fn score(
    shared: &Arc<Shared>,
    net: &Net,
    deck: &DeckList,
    opponents: &[DeckList],
    games: u32,
    seed: u64,
    threads: usize,
) -> Result<Score, String> {
    let total = opponents.len() as u32 * games;
    let play = |i: u32| -> Result<(usize, usize, u32), String> {
        let (opponent, game) = ((i / games) as usize, i % games);
        let mut setup = GameSetup::new(
            [deck.clone(), opponents[opponent].clone()],
            seed.wrapping_add(opponent as u64 * 100_000 + u64::from(game)),
        );
        let first = (game % 2) as usize;
        setup.first_player = Some(PlayerId(first as u8));
        let mut a = NeuralPlayer::new(net.clone(), cpu(), 0.0, setup.seed ^ 0xA);
        let mut b = NeuralPlayer::new(net.clone(), cpu(), 0.0, setup.seed ^ 0xB);
        let mut players: [&mut dyn Player; 2] = [&mut a, &mut b];
        let labels = ["deck".to_string(), "opponent".to_string()];
        let (_, record) =
            play_game(shared.clone(), &setup, &mut players, labels).map_err(|e| e.to_string())?;
        let half_points = match record.result {
            Some(GameResult::Win { winner, reason }) if reason != WinReason::DeckOut => {
                if winner == PlayerId(0) { 2 } else { 0 }
            }
            _ => 1,
        };
        Ok((opponent, first, half_points))
    };
    let threads = threads.clamp(1, total.max(1) as usize);
    let played: Vec<Result<Vec<_>, String>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|w| {
                let play = &play;
                scope.spawn(move || (w as u32..total).step_by(threads).map(play).collect())
            })
            .collect();
        workers
            .into_iter()
            .map(|h| h.join().expect("a game panicked"))
            .collect()
    });
    let mut score = Score {
        against: vec![[(0, 0); 2]; opponents.len()],
    };
    for part in played {
        for (opponent, first, half_points) in part? {
            let s = &mut score.against[opponent][first];
            s.0 += half_points;
            s.1 += 1;
        }
    }
    Ok(score)
}
