//! What the network reads from card text (`ygo_ai::meaning`).

use std::collections::HashMap;
use std::sync::Arc;

use ygo_ai::encode::{CARD_F, DECK_FLAG, encode};
use ygo_ai::meaning::{MEANING_F, meaning, name};
use ygo_data::{CardId, CardKind};
use ygo_engine::testing::{bundle, shared_from};
use ygo_engine::{DeckList, Game, GameSetup, PlayerId, PlayerView, Shared};

/// The number called `what` for the card called `card`.
fn read(card: &str, what: &str) -> f32 {
    let b = bundle();
    let c = b.cards.iter().find(|c| c.name == card).expect(card);
    let i = (0..MEANING_F).find(|&i| name(i) == what).expect(what);
    meaning(&c.text)[i]
}

#[test]
fn card_text_becomes_what_the_card_does() {
    for (card, what, value) in [
        ("Pot of Greed", "draw: you", 0.4),
        ("Pot of Greed", "destroy monster: opponent", 0.0),
        ("Graceful Charity", "draw: you", 0.6),
        ("Graceful Charity", "discard: you", 0.4),
        ("Raigeki", "destroy monster: opponent", 1.0),
        ("Raigeki", "destroy monster: you", 0.0),
        ("Dark Hole", "destroy monster: either", 1.0),
        ("Heavy Storm", "destroy spell/trap: either", 1.0),
        ("Mystical Space Typhoon", "destroy spell/trap: either", 0.2),
        ("Mirror Force", "destroy monster: opponent", 1.0),
        ("Mirror Force", "attack", 1.0),
        ("Change of Heart", "take control: opponent", 0.2),
        ("Monster Reborn", "special summon: you", 0.2),
        ("Hinotama", "damage to opponent", 0.25),
        ("Tremendous Fire", "damage to opponent", 0.5),
        ("Tremendous Fire", "damage to you", 0.25),
        ("Red Medicine", "you gain LP", 0.25),
        ("Upstart Goblin", "opponent gains LP", 0.5),
        ("Premature Burial", "pay LP", 0.4),
        ("Sangan", "search: you", 0.2),
        ("Sangan", "ATK at most", 0.75),
        ("Magician of Faith", "recover: you", 0.2),
        ("Umi", "Fish", 1.0),
        ("Umi", "Machine", -1.0),
        ("Beast Fangs", "Beast", 1.0),
        ("Mystical Moon", "Beast-Warrior", 1.0),
        ("Mystical Moon", "Beast", 0.0),
    ] {
        let got = read(card, what);
        assert!((got - value).abs() < 1e-6, "{card}, {what}: {got}");
    }
}

/// Old and new wording of one effect read the same.
#[test]
fn wording_does_not_matter() {
    for (a, b) in [
        (
            "Inflict 500 damage to your opponent.",
            "Inflict 500 points of damage to your opponent's Life Points.",
        ),
        ("Gain 500 LP.", "Increase your Life Points by 500 points."),
    ] {
        assert_eq!(meaning(a), meaning(b), "{a} / {b}");
    }
}

#[test]
fn numbers_stay_small() {
    for c in bundle().cards.iter() {
        for (i, x) in meaning(&c.text).iter().enumerate() {
            assert!(x.abs() <= 5.0, "{}: {} is {x}", c.name, name(i));
        }
    }
}

/// The vector the network gets for `card` in the viewer's own Deck, or in
/// their Extra Deck.
fn look(shared: &Arc<Shared>, card: CardId, kind: CardKind) -> Vec<u32> {
    let fusion = kind == CardKind::Fusion;
    let filler = CardId(89631139); // Blue-Eyes White Dragon
    let deck = DeckList {
        main: vec![if fusion { filler } else { card }; 40],
        extra: if fusion { vec![card] } else { Vec::new() },
    };
    let mut setup = GameSetup::new([deck.clone(), deck], 1);
    setup.first_player = Some(PlayerId(0));
    let game = Game::new(shared.clone(), &setup).unwrap();
    let encoded = encode(&PlayerView::new(&game).unwrap());
    // Numbers 2 to 7 are the kind, in `CardKind::ALL` order.
    let kind = 2 + CardKind::ALL.iter().position(|k| *k == kind).unwrap();
    let vector = encoded
        .cards
        .chunks(CARD_F)
        .find(|c| c[kind] == 1.0 && (fusion || c[DECK_FLAG] == 1.0))
        .expect("the card is in the deck");
    vector.iter().map(|x| x.to_bits()).collect()
}

/// Cards that do different things look different to the network. Only
/// monsters without an effect may share a look: with the same numbers they
/// are the same card in play.
#[test]
fn no_two_cards_with_effects_look_the_same() {
    let shared = shared_from(ygo_cards::registry());
    let mut looks: HashMap<Vec<u32>, Vec<String>> = HashMap::new();
    for c in bundle().cards.iter() {
        if c.kind() != CardKind::Normal {
            looks
                .entry(look(&shared, c.id, c.kind()))
                .or_default()
                .push(c.name.clone());
        }
    }
    let same: Vec<_> = looks.values().filter(|names| names.len() > 1).collect();
    assert!(same.is_empty(), "these cards look the same: {same:?}");
}
