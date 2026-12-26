//! Decks built by a network keep the limits, and a score is the same for
//! any number of threads.

use std::sync::Arc;

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_ai::encode::{ACTION_F, ACTION_ROWS, CARD_F, GLOBAL_F, encode_pick};
use ygo_ai::neural::{Judge, Net, cpu};
use ygo_data::{Bundle, CardId, DeckProblem, OwnedCard, check_deck};
use ygo_deckbuilder::picks::build::{build, forecast};
use ygo_deckbuilder::picks::odds::odds;
use ygo_deckbuilder::picks::pool::Pool;
use ygo_deckbuilder::picks::score::score;
use ygo_engine::testing::{bundle, pool_list, sample_deck, shared_from, three_copies};
use ygo_engine::{DeckList, Shared};

const GRAVITY_BIND: CardId = CardId(85742772);
const POT_OF_GREED: CardId = CardId(55144522);

fn setup() -> (Bundle, Arc<Shared>) {
    (bundle(), shared_from(ygo_cards::registry()))
}

fn id(b: &Bundle, name: &str) -> CardId {
    b.cards.iter().find(|c| c.name == name).expect(name).id
}

/// An untrained network picks anything at all, so what keeps the deck
/// legal is the pool.
#[test]
fn built_decks_are_legal_and_owned() {
    let (b, shared) = setup();
    // About a fifth of the cards, so the test is quick.
    let owned = three_copies(|c| c.0 % 5 == 0);
    let pool = Pool::new(&b, shared, Some(&owned));
    let net = Net::new(&cpu());
    let mut rng = ChaCha8Rng::seed_from_u64(3);
    for temperature in [0.0, 1.0, 1.0] {
        let main = build(&mut Judge::from(&net), &pool, &[], temperature, &mut rng).unwrap();
        assert_eq!(main.len(), b.rules.deck.main_min);
        assert!(!pool.locks_itself(&main));
        let deck = pool.deck("test", Some("owner"), &main);
        let problems = check_deck(&deck, &b.cards, &b.banlist, &b.rules, Some(&owned));
        assert_eq!(problems, Vec::<DeckProblem>::new());
        let f = forecast(&mut Judge::from(&net), &pool, &main);
        assert!((0.0..=1.0).contains(&f), "{f}");
    }
}

#[test]
fn options_keep_the_ban_list_and_the_copies_owned() {
    let (b, shared) = setup();
    let fissure = id(&b, "Fissure");
    let mut owned = three_copies(|_| false);
    owned.cards = vec![
        OwnedCard {
            id: POT_OF_GREED,
            name: None,
            copies: 3,
        },
        OwnedCard {
            id: fissure,
            name: None,
            copies: 2,
        },
    ];
    let pool = Pool::new(&b, shared.clone(), Some(&owned));
    let mut both = vec![POT_OF_GREED, fissure];
    both.sort_unstable();
    assert_eq!(pool.options(&[]), both);
    // Limited to 1; and only two Fissures are owned.
    assert_eq!(pool.options(&[POT_OF_GREED]), [fissure]);
    assert_eq!(pool.options(&[POT_OF_GREED, fissure, fissure]), []);
    // Three cards cannot fill a deck.
    let mut rng = ChaCha8Rng::seed_from_u64(1);
    let err = build(
        &mut Judge::from(&Net::new(&cpu())),
        &pool,
        &[],
        0.0,
        &mut rng,
    )
    .unwrap_err();
    assert!(err.contains("only 3 cards"), "{err}");
    // Without a collection the whole Main Deck pool is on offer.
    let all = Pool::new(&b, shared, None);
    assert_eq!(all.options(&[]).len(), 510);
}

/// Gravity Bind stops Level 4 or higher: at most half of the monsters.
#[test]
fn a_deck_never_locks_itself() {
    let (b, shared) = setup();
    let pool = Pool::new(&b, shared, None);
    let big = id(&b, "Summoned Skull");
    let small = id(&b, "Man-Eater Bug");
    assert!(pool.locks_itself(&[GRAVITY_BIND, big]));
    assert!(!pool.locks_itself(&[GRAVITY_BIND, big, small]));
    assert!(!pool.options(&[big]).contains(&GRAVITY_BIND));
    assert!(!pool.options(&[GRAVITY_BIND]).contains(&big));
    assert!(pool.options(&[GRAVITY_BIND, small]).contains(&big));
}

#[test]
fn fusions_come_with_their_materials() {
    let (b, shared) = setup();
    let pool = Pool::new(&b, shared, None);
    let [poly, gaia, curse, thunder] = [
        "Polymerization",
        "Gaia The Fierce Knight",
        "Curse of Dragon",
        "Thunder Dragon",
    ]
    .map(|n| id(&b, n));
    let champion = id(&b, "Gaia the Dragon Champion");
    let twin = id(&b, "Twin-Headed Thunder Dragon");
    assert_eq!(pool.extra_for(&[poly, gaia, curse, thunder]), [champion]);
    assert_eq!(pool.extra_for(&[poly, thunder, thunder]), [twin]);
    assert_eq!(pool.extra_for(&[gaia, curse]), []);
}

/// A pick has the sizes the network takes, and cards that look the same
/// differ by the copies already picked.
#[test]
fn a_pick_encodes_like_a_decision() {
    let (b, shared) = setup();
    let [left, right] = [
        "Left Leg of the Forbidden One",
        "Right Leg of the Forbidden One",
    ]
    .map(|n| id(&b, n));
    let e = encode_pick(&shared, &[left], &[left, right, POT_OF_GREED]).full(&shared);
    assert_eq!(e.cards.len(), CARD_F);
    assert_eq!(e.globals.len(), GLOBAL_F);
    assert_eq!(e.action_count(), 3);
    assert!(e.actions.iter().chain(&e.globals).all(|x| x.abs() <= 10.0));
    let a: Vec<&[f32]> = e.actions.chunks(ACTION_F).collect();
    assert_ne!(a[0], a[1]);
    // A network with a card table reads which card is which.
    let row = |id| u32::from(shared.pool.index_of(id).unwrap().0) + 1;
    assert_eq!(e.card_rows, [row(left)]);
    let options: Vec<u32> = e.action_rows.chunks(ACTION_ROWS).map(|r| r[0]).collect();
    assert_eq!(options, [left, right, POT_OF_GREED].map(row));
    let e = encode_pick(&shared, &[], &[left, right]).full(&shared);
    let a: Vec<&[f32]> = e.actions.chunks(ACTION_F).collect();
    assert_eq!(a[0], a[1]);
}

#[test]
fn a_score_counts_every_game_once() {
    let (_, shared) = setup();
    let net = Net::new(&cpu());
    let deck = sample_deck("owner_slot3_40.json");
    let opponents: Vec<DeckList> = vec![sample_deck("owner_exodia_40.json"), pool_list(0)];
    let run = |threads| {
        score(
            &shared,
            &Judge::from(&net),
            &deck,
            &opponents,
            2,
            9,
            threads,
        )
        .unwrap()
    };
    let one = run(1);
    assert_eq!(one, run(3));
    assert_eq!(one.games(), 4);
    assert!(one.against.iter().flatten().all(|s| s.1 == 1));
    let mut twice = one.clone();
    twice.add(&one);
    assert_eq!(twice.games(), 8);
    assert_eq!(twice.mean(), one.mean());
}

#[test]
fn odds_read_the_opening_cards() {
    let (b, shared) = setup();
    let pool = Pool::new(&b, shared, None);
    // Ten 1800 ATK monsters, one removal Spell and 29 cards that do
    // nothing for an opening hand.
    let mut main = vec![id(&b, "La Jinn the Mystical Genie of the Lamp"); 10];
    main.push(id(&b, "Raigeki"));
    main.resize(40, POT_OF_GREED);
    let o = odds(&pool, &main);
    // C(30, 6) / C(40, 6).
    assert!((o.no_monster - 0.154_695).abs() < 1e-5, "{o:?}");
    assert!((o.attacker - 0.845_305).abs() < 1e-5, "{o:?}");
    assert!((o.removal - 0.25).abs() < 1e-9, "{o:?}");
    assert_eq!(o.boost, 0.0);
}
