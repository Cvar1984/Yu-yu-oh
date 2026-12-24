//! `ygo build-deck` end to end with an untrained network: a legal deck
//! file, with its results, that loads again.

use ygo_ai::neural::{Net, cpu};
use ygo_cli::bots::Bots;
use ygo_cli::build_deck::{BuildOptions, enemies, run};
use ygo_data::{Collection, Deck, check_deck};
use ygo_engine::testing::{bundle, root};

#[test]
fn a_built_deck_is_saved_with_its_results() {
    let b = bundle();
    let collection = Collection::load(&root().join("data/collection_save_b.json")).unwrap();
    let opponents = enemies(&root().join("data/decks"), &b).unwrap();
    assert_eq!(opponents.len(), 6);
    let out = std::env::temp_dir().join(format!("ygo-built-{}.json", std::process::id()));
    let (deck, score) = run(
        &b,
        Bots::new(&b).shared,
        &Net::new(&cpu()),
        &BuildOptions {
            collection: Some(&collection),
            played_by: "save B",
            out: &out,
            name: "Test",
            opponents: &opponents[..1],
            tries: 2,
            temperature: 1.0,
            games: 1,
            seed: 1,
            threads: 2,
        },
    )
    .unwrap();
    let saved = Deck::load(&out).unwrap();
    std::fs::remove_file(&out).ok();
    assert_eq!(saved, deck);
    assert_eq!(saved.played_by.as_deref(), Some("save B"));
    // Measured again on five times the games.
    assert_eq!(score.games(), 5);
    let problems = check_deck(&deck, &b.cards, &b.banlist, &b.rules, Some(&collection));
    assert!(problems.is_empty(), "{problems:?}");
}
