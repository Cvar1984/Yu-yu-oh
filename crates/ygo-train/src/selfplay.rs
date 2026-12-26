//! Self-play (M6 step 5, AlphaZero): the network-guided search
//! (`ygo_ai::mcts`) plays both sides; at each decision with a choice the
//! search's visit shares become the policy target, and the game's result
//! for the decider the value target. In the first `explore_turns` turns a
//! move is drawn in proportion to its visits, so games differ; after that
//! the most visited move is played.
//!
//! The Exodia bootstrap (owner, 2026-12-04, `docs/exodia-plan.md`): with
//! `keep_pieces`, the search may not choose a move that sends one of its own
//! Exodia cards from the hand or Deck anywhere but the hand (a Summon, a
//! discard, a Painful Choice pick) while another move remains. Exodia wins
//! are too rare for self-play to find otherwise; the rule is used only to
//! make training games, for the first generations.
//!
//! `play_alone` makes games that teach a network to play as it already
//! does: no search, its own move probabilities and its own value of each
//! position are the targets.
//! A network that learns another job beside them (building decks) keeps its
//! playing (`ygo train --keep-playing`, `docs/one-model-plan.md`).

use std::sync::Arc;

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use ygo_ai::encode::encode;
use ygo_ai::mcts::{MctsPlayer, MctsSettings};
use ygo_ai::neural::{Judge, NeuralPlayer, pick};
use ygo_engine::{
    Action, Game, GameRecord, GameResult, GameSetup, InstanceId, Location, PlayerView, RecordError,
    SetupError, Shared, Tag,
};

use crate::imitation::Sample;

/// A self-play game with the search's visit shares at each decision with
/// a choice: the index of the action in the record and the shares over
/// the legal actions there.
#[derive(Debug, Clone)]
pub struct SelfPlayGame {
    pub record: GameRecord,
    pub targets: Vec<(usize, Vec<f32>)>,
    /// `play_alone`: what the network expected for the decider at each of
    /// `targets`, the value to learn. Empty after a search, where the game's
    /// result is.
    pub values: Vec<f32>,
}

/// `action` sends one of the decider's Exodia cards (the head or a piece)
/// that it names from their hand or Deck anywhere but their hand. Worked
/// out on a copy of the game, so it holds for every card script.
pub fn loses_exodia_card(game: &Game, action: &Action) -> bool {
    let Some(decision) = game.pending_decision() else {
        return false;
    };
    let named: Vec<InstanceId> = match action {
        Action::Discard { card } | Action::Choose { card } => vec![*card],
        Action::Summon { card, tributes, .. } => std::iter::once(*card)
            .chain(tributes.iter().copied())
            .collect(),
        Action::Activate { targets, cost, .. } => targets.iter().chain(cost).copied().collect(),
        Action::ProcedureSummon { cost, .. } => cost.clone(),
        _ => Vec::new(),
    };
    let exodia: Vec<InstanceId> = named
        .into_iter()
        .filter(|&c| {
            let i = game.instance(c);
            i.owner == decision.player
                && matches!(i.location, Location::Hand | Location::Deck)
                && game
                    .script(c)
                    .is_some_and(|s| s.has(Tag::ExodiaPiece) || s.has(Tag::ExodiaHead))
        })
        .collect();
    if exodia.is_empty() {
        return false;
    }
    let mut after = game.clone();
    if after.apply(action).is_err() {
        return false;
    }
    exodia
        .iter()
        .any(|&c| after.instance(c).location != Location::Hand)
}

/// The search's visits with the Exodia bootstrap applied: moves that lose
/// an Exodia card get none while another move remains; if the search
/// visited only those, the others share evenly.
fn keep_exodia(game: &Game, analysis: &[(Action, u32, f64)]) -> Vec<u32> {
    let mut visits: Vec<u32> = analysis.iter().map(|a| a.1).collect();
    let loses: Vec<bool> = analysis
        .iter()
        .map(|a| loses_exodia_card(game, &a.0))
        .collect();
    if loses.iter().all(|&l| l) || !loses.iter().any(|&l| l) {
        return visits;
    }
    for (v, &l) in visits.iter_mut().zip(&loses) {
        if l {
            *v = 0;
        }
    }
    if visits.iter().all(|&v| v == 0) {
        for (v, &l) in visits.iter_mut().zip(&loses) {
            *v = u32::from(!l);
        }
    }
    visits
}

/// Plays one game of `judge`'s search against itself; with `keep_pieces`,
/// under the Exodia bootstrap rule.
pub fn play(
    shared: Arc<Shared>,
    setup: &GameSetup,
    judge: &Judge,
    settings: &MctsSettings,
    explore_turns: u32,
    keep_pieces: bool,
) -> Result<SelfPlayGame, SetupError> {
    let mut rng = ChaCha8Rng::seed_from_u64(setup.seed ^ 0x5E1F);
    let mut players = [0x5A, 0x5B].map(|salt| {
        let player = NeuralPlayer::new(judge.clone(), 0.0, setup.seed ^ salt);
        MctsPlayer::new(player, settings.clone(), setup.seed ^ salt)
    });
    let labels = ["self-play".to_string(), "self-play".to_string()];
    let mut record = GameRecord::new(&shared.rules, setup, labels);
    let mut game = ygo_engine::Game::new(shared, setup)?;
    let mut targets = Vec::new();
    while let Some(view) = PlayerView::new(&game) {
        let action = if view.actions().len() == 1 {
            view.actions()[0].clone()
        } else {
            let analysis = players[view.player().index()].analyse(&view);
            let visits = if keep_pieces {
                keep_exodia(&game, &analysis)
            } else {
                analysis.iter().map(|a| a.1).collect()
            };
            let total: u32 = visits.iter().sum();
            let shares: Vec<f32> = visits
                .iter()
                .map(|&v| v as f32 / total.max(1) as f32)
                .collect();
            let pick = if game.turn() <= explore_turns && total > 0 {
                // A move drawn in proportion to its visits.
                let mut left = rng.next_u64() % u64::from(total);
                let mut chosen = visits.len() - 1;
                for (i, &v) in visits.iter().enumerate() {
                    if left < u64::from(v) {
                        chosen = i;
                        break;
                    }
                    left -= u64::from(v);
                }
                chosen
            } else {
                (0..visits.len())
                    .max_by(|&x, &y| {
                        visits[x]
                            .cmp(&visits[y])
                            .then(analysis[x].2.total_cmp(&analysis[y].2))
                    })
                    .expect("a choice has actions")
            };
            targets.push((record.actions.len(), shares));
            analysis[pick].0.clone()
        };
        record.note(&game, &action);
        game.apply(&action)
            .expect("the search chooses only among legal actions");
    }
    record.finish(&game);
    Ok(SelfPlayGame {
        record,
        targets,
        values: Vec::new(),
    })
}

/// Plays one game of `judge` alone against itself; the target at each
/// decision with a choice is its own move probabilities and value. In the first
/// `explore_turns` turns a move is drawn from them, after that the likeliest
/// is played.
pub fn play_alone(
    shared: Arc<Shared>,
    setup: &GameSetup,
    judge: &Judge,
    explore_turns: u32,
) -> Result<SelfPlayGame, SetupError> {
    let mut rng = ChaCha8Rng::seed_from_u64(setup.seed ^ 0x5E1F);
    let mut judge = judge.clone();
    let labels = ["self-play".to_string(), "self-play".to_string()];
    let mut record = GameRecord::new(&shared.rules, setup, labels);
    let mut game = Game::new(shared, setup)?;
    let (mut targets, mut values) = (Vec::new(), Vec::new());
    while let Some(view) = PlayerView::new(&game) {
        let mut chosen = 0;
        if view.actions().len() > 1 {
            let (logits, value) = judge.judge(&encode(&view));
            values.push(value);
            let top = logits.iter().copied().fold(f32::MIN, f32::max);
            let shares: Vec<f32> = logits.iter().map(|x| (x - top).exp()).collect();
            let total: f32 = shares.iter().sum();
            let temperature = if game.turn() <= explore_turns {
                1.0
            } else {
                0.0
            };
            chosen = pick(&logits, temperature, &mut rng);
            targets.push((
                record.actions.len(),
                shares.iter().map(|s| s / total).collect(),
            ));
        }
        let action = view.actions()[chosen].clone();
        record.note(&game, &action);
        game.apply(&action)
            .expect("the network chooses only among legal actions");
    }
    record.finish(&game);
    Ok(SelfPlayGame {
        record,
        targets,
        values,
    })
}

/// The training samples of a self-play game: each decision with a choice,
/// encoded, with the result for its decider as the value target (or the
/// network's own value, `SelfPlayGame::values`). The
/// policy target is the search's visit shares, or with `hard` all on its
/// most visited move (the network then learns the search's choices, not
/// the moves it only explored).
pub fn samples(
    game: &SelfPlayGame,
    shared: &Shared,
    hard: bool,
) -> Result<Vec<Sample>, RecordError> {
    let mut state = game.record.start(shared)?;
    let mut out = Vec::with_capacity(game.targets.len());
    let mut next = game.targets.iter().peekable();
    let mut values = game.values.iter();
    for (index, a) in game.record.actions.iter().enumerate() {
        if let Some((_, shares)) = next.next_if(|(i, _)| *i == index) {
            let view = PlayerView::new(&state).expect("a recorded action has a decision");
            let value = match (values.next(), game.record.result) {
                (Some(&value), _) => value,
                (_, Some(GameResult::Win { winner, .. })) if winner == view.player() => 1.0,
                (_, Some(GameResult::Win { .. })) => -1.0,
                _ => 0.0,
            };
            let action = (0..shares.len())
                .max_by(|&x, &y| shares[x].total_cmp(&shares[y]))
                .expect("a decision with a choice has actions");
            let policy = if hard {
                let mut one = vec![0.0; shares.len()];
                one[action] = 1.0;
                one
            } else {
                shares.clone()
            };
            out.push(Sample {
                encoded: encode(&view),
                action,
                policy,
                value,
            });
        }
        GameRecord::step(&mut state, index, a)?;
    }
    Ok(out)
}
