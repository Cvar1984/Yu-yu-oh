//! Mutants are legal and keep every card they do not swap in its slot;
//! random decks are legal and differ by seed.

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_data::{Bundle, Deck, check_deck};
use ygo_deckbuilder::slots::{mutate, random_deck, slots};
use ygo_engine::testing::{bundle, pool_deck, root};

/// The shipped Exodia deck and three decks made from the pool.
fn shipped() -> Vec<Deck> {
    let exodia = Deck::load(&root().join("data/decks/owner_exodia_40.json")).unwrap();
    let mut decks = vec![exodia];
    decks.extend((0..3).map(pool_deck));
    decks
}

fn problems(deck: &Deck, b: &Bundle) -> Vec<ygo_data::DeckProblem> {
    check_deck(deck, &b.cards, &b.banlist, &b.rules, None)
}

#[test]
fn mutants_are_legal_and_change_only_their_swapped_slots() {
    let b = bundle();
    let mut rng = ChaCha8Rng::seed_from_u64(7);
    let mut made = 0;
    for deck in shipped() {
        for swaps in 1..=3 {
            for _ in 0..10 {
                let Some(m) = mutate(&deck, "m".into(), &b, None, swaps, &mut rng) else {
                    continue;
                };
                made += 1;
                assert!(problems(&m, &b).is_empty(), "{:?}", problems(&m, &b));
                assert_eq!(m.extra, deck.extra, "the Extra Deck stays");
                let (old, new) = (slots(&deck), slots(&m));
                assert_eq!(old.len(), new.len());
                let changed = old.iter().zip(&new).filter(|(a, b)| a != b).count();
                assert!(
                    (1..=swaps).contains(&changed),
                    "{changed} slots changed for {swaps} swaps"
                );
            }
        }
    }
    let tried = shipped().len() * 3 * 10;
    assert!(
        made * 10 >= tried * 8,
        "most mutations succeed: {made} of {tried}"
    );
}

#[test]
fn a_saved_mutant_keeps_its_slot_order() {
    let b = bundle();
    let mut rng = ChaCha8Rng::seed_from_u64(11);
    let deck = &shipped()[0];
    let m = mutate(deck, "m".into(), &b, None, 3, &mut rng).expect("a mutant");
    let text = serde_json::to_string(&m).unwrap();
    let back = Deck::parse(&text, std::path::Path::new("mutant")).unwrap();
    assert_eq!(slots(&back), slots(&m));
    // Neighbouring copies share an entry.
    assert!(m.main.windows(2).all(|w| w[0].id != w[1].id));
}

#[test]
fn mutants_keep_their_style() {
    let b = bundle();
    let styles = ygo_data::Styles::load(&root().join("data/styles.json")).unwrap();
    let mut rng = ChaCha8Rng::seed_from_u64(5);
    for style in &styles.styles {
        let deck = Deck::load(&root().join("data/decks").join(&style.deck)).unwrap();
        let mut made = 0;
        for i in 0..30 {
            let swaps = 1 + i % 3;
            let Some(m) = mutate(&deck, "m".into(), &b, Some(style), swaps, &mut rng) else {
                continue;
            };
            made += 1;
            assert!(problems(&m, &b).is_empty(), "{}", style.name);
            assert_eq!(style.broken(&m, &b.cards), None, "{}", style.name);
        }
        assert!(
            made >= 24,
            "{}: most mutations succeed, {made} of 30",
            style.name
        );
    }
}

#[test]
fn a_swap_that_would_break_the_style_is_not_made() {
    let b = bundle();
    let deck = shipped().remove(0);
    // Every card locked at its current copies: any swap takes one out.
    let all = ygo_data::Style {
        name: "all".into(),
        deck: String::new(),
        theme: None,
        locked: deck.main.clone(),
    };
    let mut rng = ChaCha8Rng::seed_from_u64(9);
    for swaps in 1..=3 {
        assert_eq!(
            mutate(&deck, "m".into(), &b, Some(&all), swaps, &mut rng),
            None
        );
    }
    // Without the rule the same deck mutates.
    assert!(mutate(&deck, "m".into(), &b, None, 1, &mut rng).is_some());
}

#[test]
fn random_decks_are_legal_seeded_and_hold_repeated_cards() {
    let b = bundle();
    let make = |seed: u64| {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        random_deck(format!("r{seed}"), &b, 40, 5, &mut rng).expect("a legal deck")
    };
    let mut repeated = 0;
    for seed in 0..50 {
        let d = make(seed);
        assert!(problems(&d, &b).is_empty(), "{:?}", problems(&d, &b));
        assert_eq!(slots(&d).len(), 40);
        assert_eq!(d.extra.iter().map(|e| e.count).sum::<usize>(), 5);
        assert!(d.extra.iter().all(|e| e.count == 1));
        repeated += usize::from(d.main.iter().any(|e| e.count > 1));
        assert_eq!(
            slots(&make(seed)),
            slots(&d),
            "the same seed, the same deck"
        );
    }
    assert!(
        repeated >= 45,
        "most decks hold a card twice or more: {repeated} of 50"
    );
    assert_ne!(slots(&make(1)), slots(&make(2)));
}

#[test]
fn a_random_deck_outside_the_deck_rules_is_refused() {
    let b = bundle();
    let mut rng = ChaCha8Rng::seed_from_u64(3);
    assert!(random_deck("small".into(), &b, 39, 0, &mut rng).is_none());
    let big = random_deck("big".into(), &b, 60, 15, &mut rng).expect("60 and 15 are legal");
    assert_eq!(slots(&big).len(), 60);
}
