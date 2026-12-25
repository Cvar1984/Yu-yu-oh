//! Rulings found wrong by the audit of 2026-12-25 (`docs/web-and-card-audit.md`),
//! one test each.

mod psv_common;

use psv_common::*;
use ygo_cards::continuous::*;
use ygo_cards::extra_monsters::*;
use ygo_cards::extra_spells::*;
use ygo_cards::extra_traps::*;
use ygo_cards::monsters::*;
use ygo_cards::monsters_a::*;
use ygo_cards::monsters_b::*;
use ygo_cards::oneshot::*;
use ygo_cards::psv_monsters::*;
use ygo_cards::psv_spells::*;
use ygo_cards::psv_traps::*;
use ygo_cards::remaining::*;
use ygo_cards::reveal::*;
use ygo_cards::ritual::*;
use ygo_cards::spells::*;
use ygo_cards::toons::*;
use ygo_cards::traps::*;
use ygo_data::CardId;
use ygo_engine::testing::{
    CELTIC_GUARDIAN, MYSTICAL_ELF, in_hand, next_turn, pass_all, play, stacked, with_rules,
};
use ygo_engine::{
    Action, DecisionKind, DrawReason, Event, Game, GameResult, InstanceId, Location, PlayerId,
    Position, WinReason,
};

fn kind(g: &Game) -> DecisionKind {
    g.pending_decision().unwrap().kind
}

/// Activates `id` aimed at exactly `targets`, without passing.
fn aim(g: &mut Game, id: CardId, targets: &[InstanceId]) -> Vec<Event> {
    let a = activations(g, id)
        .into_iter()
        .find(|a| matches!(a, Action::Activate { targets: t, .. } if t == targets))
        .unwrap_or_else(|| panic!("{id} at {targets:?} not offered"));
    play(g, a)
}

/// Declines until `player` may activate `id`; false if that never comes
/// before the window closes.
fn offered(g: &mut Game, player: PlayerId, id: CardId) -> bool {
    while kind(g) == DecisionKind::Respond {
        if g.pending_decision().unwrap().player == player && !activations(g, id).is_empty() {
            return true;
        }
        play(g, Action::Pass);
    }
    false
}

fn five(g: &mut Game, p: PlayerId) -> Vec<InstanceId> {
    (0..5).map(|_| summon_now(g, p, PAD)).collect()
}

// ----- rules -----

#[test]
fn a_player_who_must_draw_by_an_effect_and_cannot_loses() {
    let shared = with_rules(&shared(), |r| {
        r.hand.opening_size = 39;
        r.hand.max_size = 60;
    });
    let mut g = Game::new(shared, &stacked([&[THE_BISTRO_BUTCHER], &[]], PAD)).unwrap();
    let butcher = summon_now(&mut g, P0, THE_BISTRO_BUTCHER);
    next_turn(&mut g);
    next_turn(&mut g);
    play(&mut g, Action::EnterBattlePhase);
    attack(&mut g, butcher, None);
    assert_eq!(
        g.result(),
        Some(GameResult::Win {
            winner: P0,
            reason: WinReason::DeckOut
        }),
        "one card left, two to draw"
    );
}

#[test]
fn both_players_failing_to_draw_is_a_draw() {
    let shared = with_rules(&shared(), |r| {
        r.hand.opening_size = 35;
        r.hand.max_size = 60;
    });
    let mut g = Game::new(shared, &stacked([&[CARD_DESTRUCTION], &[]], PAD)).unwrap();
    activate(&mut g, CARD_DESTRUCTION);
    assert_eq!(
        g.result(),
        Some(GameResult::Draw {
            reason: DrawReason::BothDeckOut
        })
    );
}

#[test]
fn a_set_continuous_spell_does_nothing_in_the_standby_phase() {
    let mut g = game(&[MESSENGER_OF_PEACE], &[]);
    let messenger = set_card(&mut g, P0, MESSENGER_OF_PEACE);
    next_turn(&mut g);
    next_turn(&mut g);
    assert_eq!(kind(&g), DecisionKind::MainPhase, "no question about it");
    assert_eq!(g.instance(messenger).position, Position::FaceDown);
    assert_eq!(lp(&g, P0), 8000);
}

#[test]
fn a_monster_taken_with_change_of_heart_may_be_flip_summoned_at_once() {
    let mut g = game(&[CHANGE_OF_HEART], &[MAN_EATER_BUG]);
    next_turn(&mut g);
    let bug = set_monster(&mut g, P1, MAN_EATER_BUG);
    next_turn(&mut g);
    activate_on(&mut g, CHANGE_OF_HEART, &[bug]);
    assert_eq!(g.instance(bug).controller, P0);
    assert!(
        g.legal_actions()
            .contains(&Action::FlipSummon { card: bug })
    );
}

#[test]
fn control_that_cannot_return_sends_the_monster_to_the_graveyard() {
    let mut g = game(&[CHANGE_OF_HEART], &[CALL_OF_THE_HAUNTED, DARK_HOLE]);
    next_turn(&mut g);
    let call = set_card(&mut g, P1, CALL_OF_THE_HAUNTED);
    summon_now(&mut g, P1, PAD);
    activate(&mut g, DARK_HOLE);
    next_turn(&mut g);
    next_turn(&mut g);
    let monsters = five(&mut g, P1);
    next_turn(&mut g);
    aim(&mut g, CHANGE_OF_HEART, &[monsters[0]]);
    pass_all(&mut g);
    assert_eq!(g.instance(monsters[0]).controller, P0);
    // Player 1 fills the zone again before the End Phase.
    play(&mut g, Action::EnterBattlePhase);
    assert!(offered(&mut g, P1, CALL_OF_THE_HAUNTED));
    let a = activations(&g, CALL_OF_THE_HAUNTED)[0].clone();
    play(&mut g, a);
    pass_all(&mut g);
    assert!(g.on_field(call));
    assert_eq!(g.monsters_controlled(P1).len(), 5);
    play(&mut g, Action::EndBattlePhase);
    pass_all(&mut g);
    play(&mut g, Action::EndTurn);
    assert_eq!(g.instance(monsters[0]).location, Location::Graveyard);
}

#[test]
fn an_equip_spell_whose_effect_is_negated_does_not_stay() {
    let mut g = game(&[IMPERIAL_ORDER], &[AXE_OF_DESPAIR]);
    set_card(&mut g, P0, IMPERIAL_ORDER);
    next_turn(&mut g);
    let pad = summon_now(&mut g, P1, PAD);
    let axe = in_hand(&g, P1, AXE_OF_DESPAIR);
    aim(&mut g, AXE_OF_DESPAIR, &[pad]);
    respond(&mut g, P0, IMPERIAL_ORDER, None);
    pass_all(&mut g);
    assert_eq!(g.instance(axe).location, Location::Graveyard);
}

#[test]
fn swords_destroyed_in_its_own_chain_flips_nothing() {
    let mut g = game(
        &[SWORDS_OF_REVEALING_LIGHT],
        &[MYSTICAL_SPACE_TYPHOON, MYSTICAL_ELF],
    );
    next_turn(&mut g);
    set_card(&mut g, P1, MYSTICAL_SPACE_TYPHOON);
    let elf = set_monster(&mut g, P1, MYSTICAL_ELF);
    next_turn(&mut g);
    let swords = in_hand(&g, P0, SWORDS_OF_REVEALING_LIGHT);
    let a = activations(&g, SWORDS_OF_REVEALING_LIGHT)[0].clone();
    play(&mut g, a);
    respond(&mut g, P1, MYSTICAL_SPACE_TYPHOON, Some(&[swords]));
    pass_all(&mut g);
    assert_eq!(g.instance(swords).location, Location::Graveyard);
    assert_eq!(g.instance(elf).position, Position::FaceDownDefense);
}

#[test]
fn a_change_until_the_end_of_the_turn_ends_when_the_monster_leaves_the_field() {
    let mut g = game(
        &[RUSH_RECKLESSLY, DARK_HOLE, MONSTER_REBORN, CELTIC_GUARDIAN],
        &[],
    );
    let celtic = summon_now(&mut g, P0, CELTIC_GUARDIAN);
    activate_on(&mut g, RUSH_RECKLESSLY, &[celtic]);
    assert_eq!(g.atk(celtic), 2100);
    activate(&mut g, DARK_HOLE);
    activate_on(&mut g, MONSTER_REBORN, &[celtic]);
    answer(&mut g, 0);
    assert_eq!(g.atk(celtic), 1400);
}

#[test]
fn a_change_until_the_end_of_the_turn_ends_when_the_monster_turns_face_down() {
    let mut g = game(
        &[RUSH_RECKLESSLY, DARKNESS_APPROACHES, CELTIC_GUARDIAN],
        &[],
    );
    let celtic = summon_now(&mut g, P0, CELTIC_GUARDIAN);
    activate_on(&mut g, RUSH_RECKLESSLY, &[celtic]);
    activate_on(&mut g, DARKNESS_APPROACHES, &[celtic]);
    assert_eq!(g.instance(celtic).position, Position::FaceDownDefense);
    assert_eq!(g.atk(celtic), 1400);
}

#[test]
fn a_monster_that_came_back_may_use_its_once_per_turn_effect_again() {
    let mut g = game(&[CATAPULT_TURTLE, MONSTER_REBORN], &[]);
    let pad = summon_now(&mut g, P0, PAD);
    let turtle = in_hand(&g, P0, CATAPULT_TURTLE);
    play(
        &mut g,
        Action::Summon {
            card: turtle,
            tributes: vec![pad],
            face_down: false,
        },
    );
    pass_all(&mut g);
    activate(&mut g, CATAPULT_TURTLE);
    assert_eq!(
        g.instance(turtle).location,
        Location::Graveyard,
        "it threw itself"
    );
    activate_on(&mut g, MONSTER_REBORN, &[turtle]);
    answer(&mut g, 0);
    assert!(!activations(&g, CATAPULT_TURTLE).is_empty());
}

#[test]
fn counter_traps_answer_a_spell_in_the_damage_step() {
    let mut g = game(&[RUSH_RECKLESSLY, CELTIC_GUARDIAN], &[MAGIC_JAMMER]);
    let celtic = summon_now(&mut g, P0, CELTIC_GUARDIAN);
    next_turn(&mut g);
    set_card(&mut g, P1, MAGIC_JAMMER);
    let pad = summon_now(&mut g, P1, PAD);
    next_turn(&mut g);
    play(&mut g, Action::EnterBattlePhase);
    pass_all(&mut g);
    play(
        &mut g,
        Action::Attack {
            attacker: celtic,
            target: Some(pad),
        },
    );
    while g.window().map(|w| w.0) != Some(ygo_engine::WindowKind::DamageCalculation) {
        play(&mut g, Action::Pass);
    }
    assert!(offered(&mut g, P0, RUSH_RECKLESSLY));
    aim(&mut g, RUSH_RECKLESSLY, &[celtic]);
    assert!(offered(&mut g, P1, MAGIC_JAMMER));
}

// ----- summons onto a full field -----

#[test]
fn a_toon_may_tribute_its_way_onto_a_full_field() {
    let mut g = game(&[TOON_WORLD, TOON_SUMMONED_SKULL, TOON_MERMAID], &[]);
    activate(&mut g, TOON_WORLD);
    five(&mut g, P0);
    let skull = in_hand(&g, P0, TOON_SUMMONED_SKULL);
    let mermaid = in_hand(&g, P0, TOON_MERMAID);
    let summons = |c: InstanceId| {
        g.legal_actions()
            .iter()
            .filter(|a| matches!(a, Action::ProcedureSummon { card, .. } if *card == c))
            .count()
    };
    assert_eq!(summons(skull), 10, "five Tributes, two positions");
    assert_eq!(summons(mermaid), 0, "it Tributes nothing: no zone for it");
}

#[test]
fn a_ritual_summon_may_tribute_its_way_onto_a_full_field() {
    let mut g = game(&[BLACK_ILLUSION_RITUAL, RELINQUISHED], &[]);
    let monsters = five(&mut g, P0);
    let offers = activations(&g, BLACK_ILLUSION_RITUAL);
    assert_eq!(offers.len(), 5, "only a monster on the field makes room");
    play(&mut g, offers[0].clone());
    pass_all(&mut g);
    answer(&mut g, 0);
    assert!(monsters.iter().any(|&m| !g.on_field(m)));
    assert!(
        g.monsters_controlled(P0)
            .iter()
            .any(|&m| g.stats(m).id == RELINQUISHED)
    );
}

// ----- Equip Cards and cards that only look like them -----

/// Player 0's Celtic Guardian under player 1's Shadow Spell, in player
/// 0's Main Phase with `hand`.
fn shadowed(hand: &[CardId], monster: CardId) -> (Game, InstanceId, InstanceId) {
    let mut top = vec![monster];
    top.extend_from_slice(hand);
    let mut g = game(&top, &[SHADOW_SPELL]);
    let m = summon_now(&mut g, P0, monster);
    next_turn(&mut g);
    let shadow = set_card(&mut g, P1, SHADOW_SPELL);
    next_turn(&mut g);
    play(&mut g, Action::EnterBattlePhase);
    if g.pending_decision().unwrap().player != P1 {
        play(
            &mut g,
            Action::Attack {
                attacker: m,
                target: None,
            },
        );
    }
    respond(&mut g, P1, SHADOW_SPELL, Some(&[m]));
    pass_all(&mut g);
    assert_eq!(g.equip_target(shadow), Some(m));
    play(&mut g, Action::EndBattlePhase);
    pass_all(&mut g);
    (g, m, shadow)
}

#[test]
fn eternal_rest_spares_a_monster_under_shadow_spell() {
    let (g, _, _) = shadowed(&[ETERNAL_REST], CELTIC_GUARDIAN);
    assert!(
        activations(&g, ETERNAL_REST).is_empty(),
        "nothing is equipped"
    );
}

#[test]
fn maha_vailo_does_not_count_shadow_spell() {
    let (g, maha, _) = shadowed(&[], MAHA_VAILO);
    assert_eq!(g.atk(maha), 1550 - 700);
}

#[test]
fn tailor_of_the_fickle_moves_only_equip_cards() {
    let (mut g, _, _) = shadowed(&[TAILOR_OF_THE_FICKLE], CELTIC_GUARDIAN);
    summon_now(&mut g, P0, PAD);
    assert!(activations(&g, TAILOR_OF_THE_FICKLE).is_empty());
}

#[test]
fn tailor_of_the_fickle_moves_snatch_steal_and_its_control() {
    let mut g = game(&[SNATCH_STEAL, TAILOR_OF_THE_FICKLE], &[]);
    next_turn(&mut g);
    let first = summon_now(&mut g, P1, PAD);
    let second = summon_now(&mut g, P1, PAD);
    next_turn(&mut g);
    let snatch = in_hand(&g, P0, SNATCH_STEAL);
    activate_on(&mut g, SNATCH_STEAL, &[first]);
    assert_eq!(g.instance(first).controller, P0);
    activate_on(&mut g, TAILOR_OF_THE_FICKLE, &[snatch, second]);
    assert_eq!(g.equip_target(snatch), Some(second));
    assert_eq!(g.instance(second).controller, P0);
    assert_eq!(g.instance(first).controller, P1, "the first goes home");
}

#[test]
fn premature_burial_cannot_be_moved_to_a_monster_in_the_graveyard() {
    let mut g = game(&[PREMATURE_BURIAL, TAILOR_OF_THE_FICKLE, DARK_HOLE], &[]);
    let a = summon_now(&mut g, P0, PAD);
    summon_now(&mut g, P0, PAD);
    activate(&mut g, DARK_HOLE);
    activate_on(&mut g, PREMATURE_BURIAL, &[a]);
    assert!(activations(&g, TAILOR_OF_THE_FICKLE).is_empty());
}

#[test]
fn armored_glass_leaves_shadow_spell_working() {
    let (mut g, celtic, shadow) = shadowed(&[AXE_OF_DESPAIR, ARMORED_GLASS], CELTIC_GUARDIAN);
    set_card(&mut g, P0, ARMORED_GLASS);
    next_turn(&mut g);
    next_turn(&mut g);
    aim(&mut g, AXE_OF_DESPAIR, &[celtic]);
    pass_until_offer(&mut g, P0, ARMORED_GLASS);
    let a = activations(&g, ARMORED_GLASS)[0].clone();
    play(&mut g, a);
    pass_all(&mut g);
    assert!(!g.negated(shadow));
    assert_eq!(
        g.atk(celtic),
        1400 - 700,
        "the Axe is off, Shadow Spell is not"
    );
}

fn pass_until_offer(g: &mut Game, player: PlayerId, id: CardId) {
    assert!(offered(g, player, id), "{id} is offered");
}

// ----- single cards -----

#[test]
fn thunder_dragon_may_fetch_only_one() {
    let mut g = game(
        &with_deck(&[THUNDER_DRAGON], &[THUNDER_DRAGON, THUNDER_DRAGON]),
        &[],
    );
    activate(&mut g, THUNDER_DRAGON);
    let a = g.legal_actions()[0].clone();
    play(&mut g, a);
    answer(&mut g, 1);
    assert_eq!(kind(&g), DecisionKind::MainPhase);
    assert_eq!(in_deck(&g, P0, THUNDER_DRAGON), 1);
}

#[test]
fn the_flute_may_summon_only_one_dragon() {
    let mut g = game(
        &[
            THE_FLUTE_OF_SUMMONING_DRAGON,
            KOUMORI_DRAGON,
            KOUMORI_DRAGON,
            LORD_OF_D,
        ],
        &[],
    );
    summon_now(&mut g, P0, LORD_OF_D);
    activate(&mut g, THE_FLUTE_OF_SUMMONING_DRAGON);
    let a = g.legal_actions()[0].clone();
    play(&mut g, a);
    answer(&mut g, 0); // its position
    answer(&mut g, 1); // no second one
    assert_eq!(kind(&g), DecisionKind::MainPhase);
    assert_eq!(g.monsters_controlled(P0).len(), 2);
}

#[test]
fn magical_labyrinth_tributes_the_wall_as_its_cost() {
    let mut g = game(
        &with_deck(&[LABYRINTH_WALL, MAGICAL_LABYRINTH, PAD], &[WALL_SHADOW]),
        &[SOLEMN_JUDGMENT, MYSTICAL_SPACE_TYPHOON],
    );
    let pad = summon_now(&mut g, P0, PAD);
    let wall = in_hand(&g, P0, LABYRINTH_WALL);
    play(
        &mut g,
        Action::Summon {
            card: wall,
            tributes: vec![pad],
            face_down: false,
        },
    );
    pass_all(&mut g);
    activate_on(&mut g, MAGICAL_LABYRINTH, &[wall]);
    let a = activations(&g, MAGICAL_LABYRINTH)[0].clone();
    let events = play(&mut g, a);
    let at = |f: &dyn Fn(&Event) -> bool| events.iter().position(f).unwrap();
    assert!(
        at(&|e| matches!(e, Event::Tributed { card, .. } if *card == wall))
            < at(&|e| matches!(e, Event::Activated { .. })),
        "paid before the chain link"
    );
    answer(&mut g, 0);
    assert!(
        g.monsters_controlled(P0)
            .iter()
            .any(|&m| g.stats(m).id == WALL_SHADOW)
    );
}

#[test]
fn cocoon_of_evolution_needs_a_face_up_petit_moth() {
    let mut g = game(&[PETIT_MOTH, COCOON_OF_EVOLUTION], &[]);
    set_monster(&mut g, P0, PETIT_MOTH);
    assert!(activations(&g, COCOON_OF_EVOLUTION).is_empty());
}

#[test]
fn both_noblemen_work_while_banisher_of_the_light_is_out() {
    let mut g = game(
        &[NOBLEMAN_OF_CROSSOUT, BANISHER_OF_THE_LIGHT],
        &with_deck(&[MAN_EATER_BUG], &[MAN_EATER_BUG]),
    );
    summon_now(&mut g, P0, BANISHER_OF_THE_LIGHT);
    next_turn(&mut g);
    let bug = set_monster(&mut g, P1, MAN_EATER_BUG);
    next_turn(&mut g);
    activate_on(&mut g, NOBLEMAN_OF_CROSSOUT, &[bug]);
    assert_eq!(g.instance(bug).location, Location::Banished);
    assert_eq!(
        in_deck(&g, P1, MAN_EATER_BUG),
        0,
        "the Deck's copy is banished too"
    );
}

#[test]
fn nobleman_of_crossout_shuffles_the_decks_it_searched() {
    let deck = with_deck(&[MAN_EATER_BUG], &[MAN_EATER_BUG]);
    let mut g = game(&[NOBLEMAN_OF_CROSSOUT], &deck);
    next_turn(&mut g);
    let bug = set_monster(&mut g, P1, MAN_EATER_BUG);
    next_turn(&mut g);
    let events = aim(&mut g, NOBLEMAN_OF_CROSSOUT, &[bug]);
    for p in PlayerId::BOTH {
        assert!(events.contains(&Event::DeckShuffled { player: p }), "{p:?}");
    }
}

#[test]
fn morphing_jar_2_does_not_count_tokens() {
    let mut g = game(&[MORPHING_JAR_2, SCAPEGOAT], &[]);
    pass_all(&mut g);
    let jar = set_monster(&mut g, P0, MORPHING_JAR_2);
    // The goats come in the opponent's turn: then the jar may be flipped.
    set_card(&mut g, P0, SCAPEGOAT);
    next_turn(&mut g);
    play(&mut g, Action::EnterBattlePhase);
    pass_until_offer(&mut g, P0, SCAPEGOAT);
    let a = activations(&g, SCAPEGOAT)[0].clone();
    play(&mut g, a);
    pass_all(&mut g);
    play(&mut g, Action::EndBattlePhase);
    next_turn(&mut g);
    assert_eq!(g.monsters_controlled(P0).len(), 5);
    let deck = g.deck_size(P0);
    flip_summon(&mut g, jar);
    assert_eq!(g.deck_size(P0), deck, "one monster in, one excavated");
    assert_eq!(g.monsters_controlled(P0).len(), 1);
}

#[test]
fn type_zero_magic_crusher_works_in_the_opponents_turn() {
    let mut g = game(&[TYPE_ZERO_MAGIC_CRUSHER, HINOTAMA], &[]);
    set_card(&mut g, P0, TYPE_ZERO_MAGIC_CRUSHER);
    next_turn(&mut g);
    next_turn(&mut g);
    activate(&mut g, TYPE_ZERO_MAGIC_CRUSHER);
    play(&mut g, Action::EndTurn);
    while g.turn_player() == P0 {
        play(&mut g, Action::Pass);
    }
    pass_until_offer(&mut g, P0, TYPE_ZERO_MAGIC_CRUSHER);
    let a = activations(&g, TYPE_ZERO_MAGIC_CRUSHER)[0].clone();
    play(&mut g, a);
    pass_all(&mut g);
    assert_eq!(lp(&g, P1), 7500);
}

#[test]
fn chain_energy_charges_a_special_summon_from_the_hand() {
    let mut g = game(&[THE_FIEND_MEGACYBER, CHAIN_ENERGY], &[]);
    next_turn(&mut g);
    summon_now(&mut g, P1, PAD);
    summon_now(&mut g, P1, PAD);
    next_turn(&mut g);
    activate(&mut g, CHAIN_ENERGY);
    let before = lp(&g, P0);
    let megacyber = in_hand(&g, P0, THE_FIEND_MEGACYBER);
    let a = g
        .legal_actions()
        .into_iter()
        .find(|a| matches!(a, Action::ProcedureSummon { card, .. } if *card == megacyber))
        .unwrap();
    play(&mut g, a);
    pass_all(&mut g);
    assert_eq!(lp(&g, P0), before - 500);
}

#[test]
fn ameba_burns_only_while_face_up() {
    let mut g = game(&[CHANGE_OF_HEART], &[AMEBA]);
    next_turn(&mut g);
    let ameba = set_monster(&mut g, P1, AMEBA);
    next_turn(&mut g);
    activate_on(&mut g, CHANGE_OF_HEART, &[ameba]);
    assert_eq!(g.instance(ameba).controller, P0);
    assert_eq!(lp(&g, P0), 8000);
}

#[test]
fn a_face_down_toon_outlives_toon_world() {
    let mut g = game(
        &[
            TOON_WORLD,
            TOON_MERMAID,
            DARKNESS_APPROACHES,
            MYSTICAL_SPACE_TYPHOON,
        ],
        &[],
    );
    activate(&mut g, TOON_WORLD);
    let world = g.spells_traps_controlled(P0)[0];
    let mermaid = in_hand(&g, P0, TOON_MERMAID);
    let a = g
        .legal_actions()
        .into_iter()
        .find(|a| matches!(a, Action::ProcedureSummon { card, .. } if *card == mermaid))
        .unwrap();
    play(&mut g, a);
    pass_all(&mut g);
    // It discards two cards: not the Typhoon.
    let typhoon = in_hand(&g, P0, MYSTICAL_SPACE_TYPHOON);
    let a = activations(&g, DARKNESS_APPROACHES)
        .into_iter()
        .find(|a| matches!(a, Action::Activate { targets, cost, .. } if targets == &[mermaid] && !cost.contains(&typhoon)))
        .unwrap();
    play(&mut g, a);
    pass_all(&mut g);
    assert_eq!(g.instance(mermaid).position, Position::FaceDownDefense);
    activate_on(&mut g, MYSTICAL_SPACE_TYPHOON, &[world]);
    assert!(g.on_field(mermaid));
}

#[test]
fn cold_wave_is_only_for_the_start_of_the_main_phase() {
    let mut g = game(&[COLD_WAVE], &[]);
    assert!(!activations(&g, COLD_WAVE).is_empty());
    summon_now(&mut g, P0, PAD);
    assert!(
        activations(&g, COLD_WAVE).is_empty(),
        "something was done first"
    );
    next_turn(&mut g);
    next_turn(&mut g);
    assert!(!activations(&g, COLD_WAVE).is_empty(), "a new turn");
}

#[test]
fn snake_fang_may_be_used_in_the_damage_step() {
    let mut g = game(&[CELTIC_GUARDIAN, SNAKE_FANG], &[MYSTICAL_ELF]);
    let celtic = summon_now(&mut g, P0, CELTIC_GUARDIAN);
    set_card(&mut g, P0, SNAKE_FANG);
    next_turn(&mut g);
    let elf = set_monster(&mut g, P1, MYSTICAL_ELF);
    next_turn(&mut g);
    play(&mut g, Action::EnterBattlePhase);
    pass_all(&mut g);
    play(
        &mut g,
        Action::Attack {
            attacker: celtic,
            target: Some(elf),
        },
    );
    while g.window().map(|w| w.0) != Some(ygo_engine::WindowKind::DamageCalculation) {
        play(&mut g, Action::Pass);
    }
    assert!(!activations(&g, SNAKE_FANG).is_empty());
}

#[test]
fn drill_bug_also_works_when_it_is_attacked() {
    let mut g = game(&with_deck(&[DRILL_BUG], &[PARASITE_PARACIDE]), &[AMEBA]);
    let bug = summon_now(&mut g, P0, DRILL_BUG);
    next_turn(&mut g);
    let ameba = summon_now(&mut g, P1, AMEBA);
    play(&mut g, Action::EnterBattlePhase);
    pass_all(&mut g);
    play(
        &mut g,
        Action::Attack {
            attacker: ameba,
            target: Some(bug),
        },
    );
    pass_all(&mut g);
    assert_eq!(kind(&g), DecisionKind::Triggers);
}

#[test]
fn a_monster_picked_face_down_stays_unknown_to_the_one_picking() {
    let mut g = game(&[BOMBARDMENT_BEETLE], &[MYSTICAL_ELF, MAN_EATER_BUG]);
    let beetle = set_monster(&mut g, P0, BOMBARDMENT_BEETLE);
    next_turn(&mut g);
    let elf = set_monster(&mut g, P1, MYSTICAL_ELF);
    let bug = set_monster(&mut g, P1, MAN_EATER_BUG);
    next_turn(&mut g);
    flip_summon(&mut g, beetle);
    assert_eq!(kind(&g), DecisionKind::Choose);
    let obs = g.observe(P0);
    assert_eq!(obs.revealed.len(), 2);
    assert!(obs.revealed.iter().all(|c| c.card().is_none()));
    choose(&mut g, elf);
    // Looked at, an Effect Monster or not; the other is still unknown.
    assert!(g.observe(P0).find(elf).unwrap().card.card().is_some());
    assert!(g.observe(P0).find(bug).unwrap().card.card().is_none());
}

#[test]
fn the_forceful_sentry_shows_the_hand_it_picks_from() {
    let mut g = game(&[THE_FORCEFUL_SENTRY], &[MYSTICAL_ELF]);
    activate(&mut g, THE_FORCEFUL_SENTRY);
    assert_eq!(kind(&g), DecisionKind::Choose);
    let elf = in_hand(&g, P1, MYSTICAL_ELF);
    assert_eq!(
        g.observe(P0).find(elf).unwrap().card.card(),
        Some(MYSTICAL_ELF)
    );
    assert_eq!(g.observe(P1).revealed, []);
}

#[test]
fn a_ritual_summon_with_the_field_not_full_still_tributes_the_hand() {
    let mut g = game(&[BLACK_ILLUSION_RITUAL, RELINQUISHED], &[]);
    let offers = activations(&g, BLACK_ILLUSION_RITUAL);
    play(&mut g, offers[0].clone());
    pass_all(&mut g);
    answer(&mut g, 0);
    assert_eq!(g.monsters_controlled(P0).len(), 1);
}

#[test]
fn a_target_gone_from_the_graveyard_is_not_added_to_the_hand() {
    let mut g = game(&[MAGICIAN_OF_FAITH, DARK_HOLE], &[DISAPPEAR]);
    summon_now(&mut g, P0, PAD);
    activate(&mut g, DARK_HOLE);
    let hole = *g
        .graveyard(P0)
        .iter()
        .find(|&&c| g.stats(c).id == DARK_HOLE)
        .unwrap();
    let magician = set_monster(&mut g, P0, MAGICIAN_OF_FAITH);
    next_turn(&mut g);
    set_card(&mut g, P1, DISAPPEAR);
    next_turn(&mut g);
    play(&mut g, Action::FlipSummon { card: magician });
    respond(&mut g, P1, DISAPPEAR, Some(&[hole]));
    pass_all(&mut g);
    assert_eq!(g.instance(hole).location, Location::Banished);
}

#[test]
fn summon_traps_answer_a_summon_in_face_up_defense_position() {
    let mut g = game(
        &[EATGABOON, TRAP_HOLE, LIGHT_OF_INTERVENTION],
        &[PETIT_MOTH, CELTIC_GUARDIAN],
    );
    set_card(&mut g, P0, EATGABOON);
    set_card(&mut g, P0, TRAP_HOLE);
    set_card(&mut g, P0, LIGHT_OF_INTERVENTION);
    next_turn(&mut g);
    next_turn(&mut g);
    activate(&mut g, LIGHT_OF_INTERVENTION);
    next_turn(&mut g);
    for (monster, trap) in [(PETIT_MOTH, EATGABOON), (CELTIC_GUARDIAN, TRAP_HOLE)] {
        let card = in_hand(&g, P1, monster);
        play(
            &mut g,
            Action::Summon {
                card,
                tributes: vec![],
                face_down: true,
            },
        );
        assert!(offered(&mut g, P0, trap));
        assert_eq!(g.instance(card).position, Position::FaceUpDefense);
        pass_all(&mut g);
    }
}
