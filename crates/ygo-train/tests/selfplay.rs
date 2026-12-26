//! Self-play (`ygo_train::selfplay`): every decision with a choice, of
//! both sides, carries the search's visit shares; the samples carry them
//! with the result for each decider; the record replays; the same seed
//! plays the same game.

use ygo_ai::encode::decision;
use ygo_ai::mcts::MctsSettings;
use ygo_ai::neural::{Judge, Net, cpu};
use ygo_engine::testing::{pool_list, shared_from};
use ygo_engine::{GameRecord, GameResult, GameSetup, PlayerView};
use ygo_train::selfplay::{SelfPlayGame, play, play_alone, samples};

fn game(net: &Net, seed: u64) -> SelfPlayGame {
    let deck = pool_list(0);
    let settings = MctsSettings {
        iterations: 4,
        ..MctsSettings::default()
    };
    play(
        shared_from(ygo_cards::registry()),
        &GameSetup::new([deck.clone(), deck], seed),
        &Judge::from(net),
        &settings,
        2,
        false,
    )
    .unwrap()
}

#[test]
fn every_choice_of_both_sides_is_labelled_and_the_record_replays() {
    let net = Net::new(&cpu());
    let shared = shared_from(ygo_cards::registry());
    let g = game(&net, 3);
    assert!(g.record.result.is_some());
    assert_eq!(
        game(&net, 3).record.actions,
        g.record.actions,
        "same seed, same game"
    );
    let mut state = g.record.start(&shared).unwrap();
    let mut expected = Vec::new();
    let mut deciders = Vec::new();
    for (i, a) in g.record.actions.iter().enumerate() {
        let view = PlayerView::new(&state).unwrap();
        if view.actions().len() > 1 {
            expected.push((i, view.actions().len()));
            deciders.push(view.player());
        }
        GameRecord::step(&mut state, i, a).unwrap();
    }
    assert!(deciders.iter().any(|p| p.index() == 0) && deciders.iter().any(|p| p.index() == 1));
    let got: Vec<(usize, usize)> = g.targets.iter().map(|(i, t)| (*i, t.len())).collect();
    assert_eq!(got, expected);
    for (_, t) in &g.targets {
        assert!((t.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{t:?}");
    }
    assert_eq!(g.record.replay(&shared).unwrap(), state);

    let s = samples(&g, &shared, false).unwrap();
    assert_eq!(s.len(), g.targets.len());
    for ((sample, (_, t)), who) in s.iter().zip(&g.targets).zip(&deciders) {
        assert_eq!(&sample.policy, t);
        let value = match g.record.result {
            Some(GameResult::Win { winner, .. }) if winner == *who => 1.0,
            Some(GameResult::Win { .. }) => -1.0,
            _ => 0.0,
        };
        assert_eq!(sample.value, value);
    }
    // Hard targets: everything on the most visited move.
    let hard = samples(&g, &shared, true).unwrap();
    for (h, soft) in hard.iter().zip(&s) {
        assert_eq!(h.action, soft.action);
        assert_eq!(h.policy.iter().sum::<f32>(), 1.0);
        assert_eq!(h.policy[h.action], 1.0);
        assert_eq!(h.value, soft.value);
    }
}

/// Games without search teach the network its own moves: every choice
/// carries the network's probabilities and the game's result, and after the
/// exploring turns the likeliest move is the one played.
#[test]
fn a_game_alone_is_labelled_with_the_networks_own_moves() {
    let shared = shared_from(ygo_cards::registry());
    let deck = pool_list(0);
    let setup = GameSetup::new([deck.clone(), deck], 5);
    let mut judge = Judge::from(&Net::new(&cpu()));
    let g = play_alone(shared.clone(), &setup, &judge, 2).unwrap();
    let again = play_alone(shared.clone(), &setup, &judge, 2).unwrap();
    assert_eq!(again.record.actions, g.record.actions);
    assert!(g.record.result.is_some());

    let mut state = g.record.start(&shared).unwrap();
    let mut targets = g.targets.iter();
    let learned = samples(&g, &shared, false).unwrap();
    let mut learned = learned.iter();
    let mut after_exploring = 0;
    for (i, a) in g.record.actions.iter().enumerate() {
        let view = PlayerView::new(&state).unwrap();
        if view.actions().len() > 1 {
            let (index, shares) = targets.next().expect("every choice has a target");
            assert_eq!((*index, shares.len()), (i, view.actions().len()));
            assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            let (logits, _) = judge.judge(&decision(&view), view.shared());
            let value = match g.record.result {
                Some(GameResult::Win { winner, .. }) if winner == view.player() => 1.0,
                Some(GameResult::Win { .. }) => -1.0,
                _ => 0.0,
            };
            assert_eq!(learned.next().unwrap().value, value);
            // Probabilities: the logs of two shares differ as the logits do.
            for (s, l) in shares.iter().zip(&logits) {
                assert!((s.ln() - shares[0].ln() - (l - logits[0])).abs() < 1e-3);
            }
            if state.turn() > 2 {
                let best = (0..logits.len())
                    .max_by(|&x, &y| logits[x].total_cmp(&logits[y]))
                    .unwrap();
                assert_eq!(a.action, view.actions()[best]);
                after_exploring += 1;
            }
        }
        GameRecord::step(&mut state, i, a).unwrap();
    }
    assert!(targets.next().is_none() && after_exploring > 0);
}

#[test]
fn a_draw_is_taught_as_bad_for_both_players() {
    let shared = shared_from(ygo_cards::registry());
    let mut setup = GameSetup::new([pool_list(0), pool_list(1)], 3);
    setup.max_turns = 2;
    let judge = Judge::from(&Net::new(&cpu()));
    let game = play_alone(shared.clone(), &setup, &judge, 0).unwrap();
    assert!(matches!(game.record.result, Some(GameResult::Draw { .. })));
    let all = samples(&game, &shared, false).unwrap();
    assert!(!all.is_empty() && all.iter().all(|s| s.value == ygo_ai::DRAW));
}
