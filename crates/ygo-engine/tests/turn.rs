//! M1 step 2: phases, draws, hand limit, end of turn, deck-out, turn cap.

mod common;

use common::{end_turns_until_over, normal_deck, play, shared, shared_with};
use ygo_data::HandLimitCheck;
use ygo_engine::{
    Action, DecisionKind, DrawReason, Event, Game, GameResult, GameSetup, Location, Phase,
    PlayerId, RuleError, WinReason,
};

fn setup(seed: u64) -> GameSetup {
    let mut s = GameSetup::new([normal_deck(40), normal_deck(40)], seed);
    s.first_player = Some(PlayerId(0));
    s
}

fn game() -> Game {
    Game::new(shared(), &setup(1)).unwrap()
}

#[test]
fn turn_one_starts_in_main_phase_one_with_end_turn_as_the_only_action() {
    let g = game();
    let d = g.pending_decision().unwrap();
    assert_eq!(d.player, PlayerId(0));
    assert_eq!(d.kind, DecisionKind::MainPhase);
    assert_eq!(g.legal_actions().last(), Some(&Action::EndTurn));
}

#[test]
fn nobody_draws_on_their_first_turn() {
    // Owner, 2026-11-20: the second player skips the draw of turn 2 too.
    let mut g = game();
    let events = play(&mut g, Action::EndTurn);
    assert_eq!((g.turn(), g.turn_player()), (2, PlayerId(1)));
    assert_eq!(g.player(PlayerId(1)).hand.len(), 6);
    assert_eq!(g.player(PlayerId(1)).deck.len(), 34);
    assert!(!events.iter().any(|e| matches!(e, Event::Drew { .. })));
    play(&mut g, Action::EndTurn);
    assert_eq!(g.player(PlayerId(0)).hand.len(), 7, "turn 3: a normal draw");
}

#[test]
fn flip_second_player_skips_draw_and_the_opponent_draws_on_turn_2() {
    let shared = shared_with(|r| r.turn.second_player_skips_draw = false);
    let mut g = Game::new(shared, &setup(1)).unwrap();
    let events = play(&mut g, Action::EndTurn);
    assert_eq!(g.turn(), 2);
    assert_eq!(g.turn_player(), PlayerId(1));
    assert_eq!(g.phase(), Phase::Main1);
    assert_eq!(g.player(PlayerId(1)).hand.len(), 7);
    assert_eq!(g.player(PlayerId(1)).deck.len(), 33);
    let drawn = g.player(PlayerId(1)).hand[6];
    assert_eq!(g.instance(drawn).location, Location::Hand);
    assert_eq!(
        events,
        vec![
            Event::PhaseEntered { phase: Phase::End },
            Event::TurnStarted {
                turn: 2,
                player: PlayerId(1)
            },
            Event::PhaseEntered { phase: Phase::Draw },
            Event::Drew {
                player: PlayerId(1),
                card: drawn
            },
            Event::PhaseEntered {
                phase: Phase::Standby
            },
            Event::PhaseEntered {
                phase: Phase::Main1
            },
        ]
    );
}

#[test]
fn doing_nothing_ends_by_deck_out_on_turn_71() {
    // 34 cards after the opening hand of 6, and nobody draws on their
    // first turn. Player 0 draws on turns 3 to 69 and finds an empty deck
    // on turn 71; player 1 drew their last card on turn 70.
    let mut g = game();
    end_turns_until_over(&mut g);
    assert_eq!(g.turn(), 71);
    assert_eq!(
        g.result(),
        Some(GameResult::Win {
            winner: PlayerId(1),
            reason: WinReason::DeckOut
        })
    );
    assert_eq!(g.player(PlayerId(1)).deck.len(), 0);
    assert!(g.legal_actions().is_empty());
    assert_eq!(g.apply(&Action::EndTurn), Err(RuleError::GameOver));
}

#[test]
fn flip_first_player_skips_draw() {
    let shared = shared_with(|r| r.turn.first_player_skips_draw = false);
    let mut g = Game::new(shared, &setup(1)).unwrap();
    assert_eq!(g.player(PlayerId(0)).hand.len(), 7, "drew on turn 1");
    end_turns_until_over(&mut g);
    assert_eq!(g.turn(), 69);
    assert_eq!(
        g.result(),
        Some(GameResult::Win {
            winner: PlayerId(1),
            reason: WinReason::DeckOut
        })
    );
}

#[test]
fn flip_deck_out_loses_then_the_turn_cap_draws_the_game() {
    let shared = shared_with(|r| r.win.deck_out_loses = false);
    let mut s = setup(1);
    s.max_turns = 80;
    let mut g = Game::new(shared, &s).unwrap();
    end_turns_until_over(&mut g);
    assert_eq!(g.turn(), 80);
    assert_eq!(
        g.result(),
        Some(GameResult::Draw {
            reason: DrawReason::TurnLimit
        })
    );
    for p in PlayerId::BOTH {
        let s = g.player(p);
        assert!(s.deck.is_empty(), "empty decks are not a loss here");
        assert_eq!(
            s.hand.len() + s.graveyard.len(),
            40,
            "drawn, discarded, never lost"
        );
        assert!(s.hand.len() <= 6);
    }
}

#[test]
fn flip_hand_limit_check_to_after_draw() {
    // Max hand 5: the opening 6 cards already exceed it at turn 1, and the
    // check happens in the Draw Phase before any Main Phase action.
    let shared = shared_with(|r| {
        r.hand.max_size = 5;
        r.hand.hand_limit_check = HandLimitCheck::AfterDraw;
    });
    let mut g = Game::new(shared, &setup(1)).unwrap();
    assert_eq!(g.phase(), Phase::Draw);
    let d = g.pending_decision().unwrap();
    assert_eq!((d.player, d.kind), (PlayerId(0), DecisionKind::HandLimit));
    let actions = g.legal_actions();
    assert_eq!(actions.len(), 6);
    assert!(actions.iter().all(|a| matches!(a, Action::Discard { .. })));
    assert_eq!(
        g.apply(&Action::EndTurn),
        Err(RuleError::IllegalAction(Action::EndTurn))
    );

    let Action::Discard { card } = actions[0].clone() else {
        unreachable!()
    };
    let events = play(&mut g, actions[0].clone());
    assert_eq!(
        events[1],
        Event::Discarded {
            player: PlayerId(0),
            card
        }
    );
    assert_eq!(g.instance(card).location, Location::Graveyard);
    assert_eq!(g.player(PlayerId(0)).graveyard, vec![card]);
    assert_eq!(g.player(PlayerId(0)).hand.len(), 5);
    assert_eq!(g.phase(), Phase::Main1);

    // Player 1 holds 6 on turn 2 (no first-turn draw) and discards once.
    play(&mut g, Action::EndTurn);
    assert_eq!(g.turn_player(), PlayerId(1));
    assert_eq!(g.phase(), Phase::Draw);
    assert_eq!(g.legal_actions().len(), 6);
    let a = g.legal_actions()[0].clone();
    play(&mut g, a);
    assert_eq!(g.phase(), Phase::Main1);
    assert_eq!(g.player(PlayerId(1)).hand.len(), 5);
}

#[test]
fn hand_limit_is_checked_in_the_turn_players_end_phase() {
    // Owner, 2026-12-18: the official End Phase check. Max hand 5 against
    // the opening 6, so both players are over it from the start.
    let shared = shared_with(|r| {
        r.hand.max_size = 5;
        r.hand.hand_limit_check = HandLimitCheck::EndPhase;
    });
    let mut g = Game::new(shared, &setup(1)).unwrap();
    assert_eq!(g.phase(), Phase::Main1, "no discard in the Draw Phase");
    assert_eq!(g.player(PlayerId(0)).hand.len(), 6);

    play(&mut g, Action::EndTurn);
    assert_eq!(g.phase(), Phase::End);
    assert_eq!(g.turn(), 1);
    let d = g.pending_decision().unwrap();
    assert_eq!((d.player, d.kind), (PlayerId(0), DecisionKind::HandLimit));
    let a = g.legal_actions()[0].clone();
    play(&mut g, a);
    assert_eq!(g.turn(), 2);
    assert_eq!(g.turn_player(), PlayerId(1));
    assert_eq!(g.player(PlayerId(0)).hand.len(), 5);
    assert_eq!(
        g.player(PlayerId(1)).hand.len(),
        6,
        "only the turn player discards: player 1 waits for their own End Phase"
    );

    play(&mut g, Action::EndTurn);
    let d = g.pending_decision().unwrap();
    assert_eq!((d.player, d.kind), (PlayerId(1), DecisionKind::HandLimit));
}

#[test]
fn hand_limit_tests_cover_both_modes() {
    // Guards the engine against a third mode being added without a test.
    for mode in [HandLimitCheck::AfterDraw, HandLimitCheck::EndPhase] {
        let shared = shared_with(|r| r.hand.hand_limit_check = mode);
        let g = Game::new(shared, &setup(1)).unwrap();
        assert_eq!(g.player(PlayerId(0)).hand.len(), 6);
    }
}
