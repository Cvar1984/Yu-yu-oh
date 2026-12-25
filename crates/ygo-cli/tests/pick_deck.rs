//! `ygo pick-deck` end to end with an untrained network: a legal deck
//! file, with its results, that loads again.

use ygo_ai::neural::{Judge, Net, cpu};
use ygo_cli::bots::Bots;
use ygo_cli::pick_deck::{BuildOptions, opponents, run};
use ygo_data::{Deck, check_deck};
use ygo_engine::testing::{bundle, root, three_copies};

#[test]
fn a_built_deck_is_saved_with_its_results() {
    let b = bundle();
    let collection = three_copies(|c| c.0 % 3 == 0);
    let opponents = opponents(&root().join("data/decks"), &b).unwrap();
    assert_eq!(opponents.len(), 2, "the owner's decks");
    let out = std::env::temp_dir().join(format!("ygo-built-{}.json", std::process::id()));
    let net = Net::new(&cpu());
    let (deck, score) = run(
        &b,
        Bots::new(&b).shared,
        &net,
        &Judge::from(&net),
        &BuildOptions {
            collection: Some(&collection),
            played_by: "owner",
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
    assert_eq!(saved.played_by.as_deref(), Some("owner"));
    // Measured again on five times the games.
    assert_eq!(score.games(), 5);
    let problems = check_deck(&deck, &b.cards, &b.banlist, &b.rules, Some(&collection));
    assert!(problems.is_empty(), "{problems:?}");
}
