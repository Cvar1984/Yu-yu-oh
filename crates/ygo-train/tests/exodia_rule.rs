//! The Exodia bootstrap rule (`selfplay::loses_exodia_card`, owner
//! 2026-12-04): a move loses an Exodia card when it sends one of the
//! decider's own Exodia cards from their hand or Deck anywhere but their
//! hand. Searches that add a piece to the hand are fine. Under the rule,
//! self-play never makes such a move while it has another.

use ygo_ai::mcts::MctsSettings;
use ygo_ai::neural::{Judge, Net, cpu};
use ygo_cards::extra_spells::GRACEFUL_CHARITY;
use ygo_cards::monsters::{EXODIA_LIMBS, EXODIA_THE_FORBIDDEN_ONE, SANGAN};
use ygo_cards::spells::DARK_HOLE;
use ygo_data::CardId;
use ygo_engine::testing::{
    CELTIC_GUARDIAN, in_hand, pass_all, play, pool_list, sample_deck, shared_from, stacked, summon,
};
use ygo_engine::{Action, DecisionKind, Game, GameSetup, PlayerId};
use ygo_train::selfplay::{self, loses_exodia_card};

const P0: PlayerId = PlayerId(0);

/// Player 0 goes first with `cards` on top of their Deck (the first six
/// in the opening hand), Celtic Guardians below.
fn game(cards: &[CardId]) -> Game {
    Game::new(
        shared_from(ygo_cards::registry()),
        &stacked([cards, &[]], CELTIC_GUARDIAN),
    )
    .unwrap()
}

fn activation(g: &Game, id: CardId) -> Action {
    g.legal_actions()
        .into_iter()
        .find(|a| matches!(a, Action::Activate { card, .. } if g.stats(*card).id == id))
        .unwrap_or_else(|| panic!("{id} not offered"))
}

fn choose_card(g: &Game, id: CardId) -> Action {
    g.legal_actions()
        .into_iter()
        .find(|a| matches!(a, Action::Choose { card } if g.stats(*card).id == id))
        .unwrap_or_else(|| panic!("{id} not offered: {:?}", g.legal_actions()))
}

#[test]
fn summoning_or_setting_a_piece_loses_it() {
    let g = game(&[EXODIA_THE_FORBIDDEN_ONE, EXODIA_LIMBS[0]]);
    let head = in_hand(&g, P0, EXODIA_THE_FORBIDDEN_ONE);
    let limb = in_hand(&g, P0, EXODIA_LIMBS[0]);
    let celtic = in_hand(&g, P0, CELTIC_GUARDIAN);
    assert!(loses_exodia_card(&g, &summon(head)));
    let set = Action::Summon {
        card: limb,
        tributes: Vec::new(),
        face_down: true,
    };
    assert!(g.legal_actions().contains(&set));
    assert!(loses_exodia_card(&g, &set));
    assert!(!loses_exodia_card(&g, &summon(celtic)));
    assert!(!loses_exodia_card(&g, &Action::EndTurn));
}

#[test]
fn discarding_a_piece_to_graceful_charity_loses_it() {
    let mut g = game(&[GRACEFUL_CHARITY, EXODIA_LIMBS[1]]);
    let charity = activation(&g, GRACEFUL_CHARITY);
    play(&mut g, charity);
    pass_all(&mut g);
    assert_eq!(g.pending_decision().unwrap().kind, DecisionKind::Choose);
    let piece = choose_card(&g, EXODIA_LIMBS[1]);
    let other = choose_card(&g, CELTIC_GUARDIAN);
    assert!(loses_exodia_card(&g, &piece));
    assert!(!loses_exodia_card(&g, &other));
}

#[test]
fn a_search_that_adds_a_piece_to_the_hand_keeps_it() {
    // Opening hand: Sangan, Dark Hole and four Celtic Guardians; Exodia
    // waits in the Deck.
    let mut g = game(&[
        SANGAN,
        DARK_HOLE,
        CELTIC_GUARDIAN,
        CELTIC_GUARDIAN,
        CELTIC_GUARDIAN,
        CELTIC_GUARDIAN,
        EXODIA_THE_FORBIDDEN_ONE,
    ]);
    let sangan = in_hand(&g, P0, SANGAN);
    play(&mut g, summon(sangan));
    pass_all(&mut g);
    let dark_hole = activation(&g, DARK_HOLE);
    play(&mut g, dark_hole);
    pass_all(&mut g);
    // Sangan's mandatory trigger resolves: pick a monster with 1500 or less ATK.
    assert_eq!(g.pending_decision().unwrap().kind, DecisionKind::Choose);
    let head = choose_card(&g, EXODIA_THE_FORBIDDEN_ONE);
    assert!(!loses_exodia_card(&g, &head));
}

#[test]
fn under_the_rule_self_play_loses_a_piece_only_when_nothing_else_is_left() {
    let shared = shared_from(ygo_cards::registry());
    let net = Net::new(&cpu());
    let settings = MctsSettings {
        iterations: 4,
        ..MctsSettings::default()
    };
    let (mut offered, mut games) = (0, 0);
    for seed in 0..4 {
        let setup = GameSetup::new([sample_deck("owner_exodia_40.json"), pool_list(0)], seed);
        let g = selfplay::play(
            shared.clone(),
            &setup,
            &Judge::from(&net),
            &settings,
            2,
            true,
        )
        .unwrap();
        let mut state = g.record.start(&shared).unwrap();
        for (i, a) in g.record.actions.iter().enumerate() {
            let actions = state.legal_actions();
            let loses: Vec<bool> = actions
                .iter()
                .map(|x| loses_exodia_card(&state, x))
                .collect();
            if loses.iter().any(|&l| l) && !loses.iter().all(|&l| l) {
                offered += 1;
                assert!(
                    !loses_exodia_card(&state, &a.action),
                    "game {seed}, action {i}: {:?} loses a piece",
                    a.action
                );
            }
            ygo_engine::GameRecord::step(&mut state, i, a).unwrap();
        }
        games += 1;
    }
    assert!(offered > 0, "{games} games never offered to lose a piece");
}
