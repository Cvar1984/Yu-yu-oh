//! The milestone M0 gate, pinned as tests: the committed data bundle loads
//! and the sample decks check out as the handoff describes.

use std::path::{Path, PathBuf};

use ygo_data::{Bundle, CardId, CardKind, Deck, GameIndex, check_deck};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn bundle() -> Bundle {
    Bundle::load(&root().join("config/rules.toml"), &root()).expect("committed data loads")
}

fn deck(name: &str) -> Deck {
    Deck::load(&root().join("data/decks").join(name)).unwrap()
}

#[test]
fn all_535_cards_load_with_the_handoff_counts() {
    let b = bundle();
    assert_eq!(b.cards.len(), 535);
    assert_eq!(
        b.cards.count_by_kind(),
        vec![
            (CardKind::Normal, 193),
            (CardKind::Effect, 119),
            (CardKind::Fusion, 26),
            (CardKind::Ritual, 5),
            (CardKind::Spell, 121),
            (CardKind::Trap, 71),
        ]
    );
    let by_index = |i: GameIndex| b.cards.iter().filter(|c| c.in_game_index == i).count();
    assert_eq!(
        [
            by_index(GameIndex::Lob),
            by_index(GameIndex::Mrd),
            by_index(GameIndex::Srl),
            by_index(GameIndex::Psv),
            by_index(GameIndex::Extra),
        ],
        [126, 144, 104, 105, 56]
    );
    // The 56 EXTRA cards are the ones data/extra_cards.txt names.
    let names = std::fs::read_to_string(root().join("data/extra_cards.txt")).unwrap();
    let mut listed: Vec<&str> = names
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut extra: Vec<&str> = b
        .cards
        .iter()
        .filter(|c| c.in_game_index == GameIndex::Extra)
        .map(|c| c.name.as_str())
        .collect();
    listed.sort();
    extra.sort();
    assert_eq!(listed, extra);
    // Handoff update, 2026-11-20: thirteen cards at 1, enemies included.
    assert_eq!(b.banlist.limits.len(), 13);
    assert!(b.banlist.limits.iter().all(|l| l.limit == 1));
    assert!(
        b.banlist.limits.iter().any(|l| l.id == CardId(72892473)),
        "Card Destruction, an EXTRA card"
    );
}

#[test]
fn every_deck_is_legal() {
    let b = bundle();
    let mut names: Vec<String> = std::fs::read_dir(root().join("data/decks"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in &names {
        let d = deck(name);
        // `enemy`: the league's fixed opponents; `owner`: the owner's decks.
        // Both use the whole card pool under the ban list (owner,
        // 2026-11-28: the save games and their collections were removed).
        assert!(
            matches!(d.played_by.as_deref(), Some("enemy" | "owner")),
            "{name}: unknown player {:?}",
            d.played_by
        );
        let problems = check_deck(&d, &b.cards, &b.banlist, &b.rules, None);
        assert!(problems.is_empty(), "{name}: {problems:#?}");
        assert_eq!(d.main_size(), 40, "{name}");
    }
    assert_eq!(
        names.iter().filter(|n| n.starts_with("enemy_")).count(),
        6,
        "the six enemy decks"
    );
}

#[test]
fn every_built_deck_is_legal_and_keeps_its_style() {
    let b = bundle();
    let styles = ygo_data::Styles::load(&root().join("data/styles.json")).unwrap();
    let dir = root().join("data/built");
    let mut built = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let d = Deck::load(&path).unwrap();
        let problems = check_deck(&d, &b.cards, &b.banlist, &b.rules, None);
        assert!(problems.is_empty(), "{}: {problems:#?}", path.display());
        // "<style> (built)", by `ygo build-deck --report`.
        let style = d
            .name
            .strip_suffix(" (built)")
            .expect("a built deck's name");
        let s = styles.styles.iter().find(|s| s.name == style).unwrap();
        assert_eq!(s.broken(&d, &b.cards), None, "{}", path.display());
        built += 1;
    }
    assert!(built >= 1);
}

#[test]
fn the_sheep_token_loads_outside_the_535_cards() {
    let b = bundle();
    let sheep = b.cards.token(CardId(73915052)).expect("tokens.json loads");
    assert_eq!(sheep.name, "Sheep Token");
    assert_eq!(b.cards.get(sheep.made_by).unwrap().name, "Scapegoat");
    assert_eq!((sheep.level, sheep.atk, sheep.def), (1, 0, 0));
    assert!(!b.cards.contains(sheep.id), "never a deck card");
    assert_eq!(b.cards.len(), 535);
}

#[test]
fn a_token_must_have_its_own_id_and_a_maker_in_the_pool() {
    let b = bundle();
    let mut token = b.cards.token(CardId(73915052)).unwrap().clone();
    // The 535 cards without their Tokens.
    let cards = || ygo_data::CardDb::from_cards(b.cards.iter().cloned().collect()).unwrap();
    token.id = CardId(73915051); // Scapegoat's own id
    assert!(cards().with_tokens(vec![token.clone()]).is_err());
    token.id = CardId(1);
    token.made_by = CardId(2);
    assert!(cards().with_tokens(vec![token]).is_err());
}

// M8: every shipped deck is one style's fixed deck, and each keeps its own
// style's rule (`data/styles.json`).
#[test]
fn every_shipped_deck_has_a_style_it_keeps() {
    use ygo_data::Styles;
    let b = bundle();
    let styles = Styles::load(&root().join("data/styles.json")).unwrap();
    styles
        .validate(&b.cards, &root().join("data/decks"))
        .unwrap();
    let mut decks: Vec<String> = std::fs::read_dir(root().join("data/decks"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    decks.sort();
    let mut styled: Vec<String> = styles.styles.iter().map(|s| s.deck.clone()).collect();
    styled.sort();
    assert_eq!(styled, decks, "one style per shipped deck");
    assert_eq!(styles.styles.len(), 12);
}

// Each way a style can be wrong fails loudly, naming the style.
#[test]
fn a_broken_style_file_is_refused() {
    use ygo_data::{DataError, Styles};
    let b = bundle();
    let decks = root().join("data/decks");
    let check = |styles: &str| {
        let text = format!(r#"{{"schema_version": 1, "styles": [{styles}]}}"#);
        Styles::parse(&text, Path::new("styles.json")).and_then(|s| s.validate(&b.cards, &decks))
    };
    let water = r#"{"name": "WATER", "deck": "owner_water_40.json", "theme": {"attribute": "WATER", "min_monsters": 15}}"#;
    assert!(check(water).is_ok());
    // The deck holds 21 WATER monsters.
    let too_many = water.replace("15", "22");
    assert!(
        matches!(check(&too_many), Err(DataError::InvalidStyle { ref style, .. }) if style == "WATER")
    );
    let both = water.replace(
        r#""attribute": "WATER""#,
        r#""attribute": "WATER", "race": "Aqua""#,
    );
    assert!(matches!(check(&both), Err(DataError::InvalidStyle { .. })));
    assert!(matches!(
        check(&format!("{water}, {water}")),
        Err(DataError::InvalidStyle { .. })
    ));
    let toon = |id: u32, count: usize| {
        format!(
            r#"{{"name": "E1", "deck": "enemy_e1_toon.json", "locked": [{{"id": {id}, "count": {count}}}]}}"#
        )
    };
    assert!(check(&toon(15259703, 3)).is_ok(), "3 Toon World");
    assert!(matches!(
        check(&toon(15259703, 4)),
        Err(DataError::InvalidStyle { .. })
    ));
    assert!(matches!(
        check(&toon(15259703, 0)),
        Err(DataError::InvalidStyle { .. })
    ));
    assert!(matches!(
        check(&toon(1, 1)),
        Err(DataError::UnknownCard { .. })
    ));
    let missing = water.replace("owner_water_40.json", "no_such_deck.json");
    assert!(matches!(check(&missing), Err(DataError::Io { .. })));
    let unknown_field = water.replace(r#""name""#, r#""colour": "blue", "name""#);
    assert!(matches!(check(&unknown_field), Err(DataError::Json { .. })));
}
