//! Mutants are legal and keep every card they do not swap in its slot.

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_data::{Bundle, Deck, check_deck};
use ygo_deckbuilder::slots::{mutate, slots};
use ygo_engine::testing::{bundle, root};

fn shipped() -> Vec<Deck> {
    let mut files: Vec<_> = std::fs::read_dir(root().join("data/decks"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files.iter().map(|p| Deck::load(p).unwrap()).collect()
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
                let Some(m) = mutate(&deck, "m".into(), &b, swaps, &mut rng) else {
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
    let m = mutate(deck, "m".into(), &b, 3, &mut rng).expect("a mutant");
    let text = serde_json::to_string(&m).unwrap();
    let back = Deck::parse(&text, std::path::Path::new("mutant")).unwrap();
    assert_eq!(slots(&back), slots(&m));
    // Neighbouring copies share an entry.
    assert!(m.main.windows(2).all(|w| w[0].id != w[1].id));
}
