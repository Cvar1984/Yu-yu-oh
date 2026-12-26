//! Players that answer the engine's decisions, and the loop that plays a
//! recorded game between two of them. The bots are the trained network
//! (`neural`, alone or guiding a search, `mcts`; feature `neural`) and the
//! uniform random player, the floor of the ladder and the engine's fuzzing
//! driver. What the network reads is `encode`.

pub mod encode;
#[cfg(feature = "neural")]
mod judge;
#[cfg(feature = "neural")]
pub mod mcts;
pub mod meaning;
#[cfg(feature = "neural")]
pub mod neural;

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ygo_engine::{
    Action, Game, GameRecord, GameResult, GameSetup, PlayerId, PlayerView, SetupError, Shared,
};

/// Anything that can answer a decision with one of the legal actions.
pub trait Player {
    /// Returns one of `view.actions()`. The view holds this player's
    /// observation; search bots also play forward in its samples.
    fn choose(&mut self, view: &PlayerView) -> Action;
}

/// What a draw is worth to both players: a punishment (owner, 2026-12-27),
/// but less than losing, so a player who is losing still saves the draw.
pub const DRAW: f32 = -0.5;

/// What `result` is worth to `player`: 1 won, -1 lost.
pub fn worth(result: GameResult, player: PlayerId) -> f32 {
    match result {
        GameResult::Win { winner, .. } if winner == player => 1.0,
        GameResult::Win { .. } => -1.0,
        GameResult::Draw { .. } => DRAW,
    }
}

/// `play` of 0 to `n` - 1 on `threads` threads, in that order. A thread
/// takes the next game when it has finished one, so a slow core or a long
/// game holds up no other.
pub fn in_parallel<T: Send>(n: u32, threads: usize, play: impl Fn(u32) -> T + Sync) -> Vec<T> {
    let next = AtomicU32::new(0);
    let worker = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                return done;
            }
            done.push((i, play(i)));
        }
    };
    let mut all: Vec<(u32, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.clamp(1, n.max(1) as usize))
            .map(|_| scope.spawn(worker))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a game panicked"))
            .collect()
    });
    all.sort_unstable_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, played)| played).collect()
}

/// Picks uniformly among the legal actions.
#[derive(Debug, Clone)]
pub struct RandomPlayer {
    rng: ChaCha8Rng,
}

impl RandomPlayer {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: ChaCha8Rng::seed_from_u64(seed),
        }
    }
}

impl Player for RandomPlayer {
    fn choose(&mut self, view: &PlayerView) -> Action {
        let actions = view.actions();
        let i = (self.rng.next_u64() % actions.len() as u64) as usize;
        actions[i].clone()
    }
}

/// Plays `game` to its end with `players[0]` and `players[1]` answering
/// for player 0 and player 1, noting every action in `record`.
pub fn play_out(
    game: &mut Game,
    players: &mut [&mut dyn Player; 2],
    record: &mut GameRecord,
) -> GameResult {
    while let Some(view) = PlayerView::new(game) {
        let action = players[view.player().index()].choose(&view);
        record.note(game, &action);
        game.apply(&action)
            .expect("players choose only among legal actions");
    }
    record.finish(game);
    game.result().expect("loop ends when the game is over")
}

/// Starts a game from `setup` and plays it to its end, returning the
/// final game and its record. `labels` name the two players in the record.
pub fn play_game(
    shared: Arc<Shared>,
    setup: &GameSetup,
    players: &mut [&mut dyn Player; 2],
    labels: [String; 2],
) -> Result<(Game, GameRecord), SetupError> {
    let mut record = GameRecord::new(&shared.rules, setup, labels);
    let mut game = Game::new(shared, setup)?;
    play_out(&mut game, players, &mut record);
    Ok((game, record))
}
