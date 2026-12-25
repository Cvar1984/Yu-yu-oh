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
fn all_536_cards_load_with_the_handoff_counts() {
    let b = bundle();
    assert_eq!(b.cards.len(), 536);
    assert_eq!(
        b.cards.count_by_kind(),
        vec![
            (CardKind::Normal, 193),
            (CardKind::Effect, 120),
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
        [126, 144, 104, 105, 57]
    );
    // The 57 EXTRA cards are the ones data/extra_cards.txt names.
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
    // The owner's game, 2026-12-18 (docs/game-card-index.txt): 28 cards at
    // 1 and 4 at 2.
    let at = |n: usize| b.banlist.limits.iter().filter(|l| l.limit == n).count();
    assert_eq!((b.banlist.limits.len(), at(1), at(2)), (32, 28, 4));
    let limit = |id: u32| {
        b.banlist
            .limits
            .iter()
            .find(|l| l.id == CardId(id))
            .map(|l| l.limit)
    };
    assert_eq!(limit(72892473), Some(1), "Card Destruction, an EXTRA card");
    assert_eq!(limit(44095762), Some(1), "Mirror Force");
    assert_eq!(limit(19613556), Some(2), "Heavy Storm");
}

#[test]
fn the_committed_hand_rules_are_the_owners() {
    // Owner, 2026-12-18: both players start with 6 cards, and the turn
    // player discards down to 6 in their End Phase.
    let hand = bundle().rules.hand;
    assert_eq!((hand.opening_size, hand.max_size), (6, 6));
    assert_eq!(hand.hand_limit_check, ygo_data::HandLimitCheck::EndPhase);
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
        // 2026-11-28: the save games and their collections were removed;
        // 2026-12-18: the decks the game's limits broke were removed).
        assert!(
            matches!(d.played_by.as_deref(), Some("enemy" | "owner")),
            "{name}: unknown player {:?}",
            d.played_by
        );
        let problems = check_deck(&d, &b.cards, &b.banlist, &b.rules, None);
        assert!(problems.is_empty(), "{name}: {problems:#?}");
        assert_eq!(d.main_size(), 40, "{name}");
    }
    assert!(!names.is_empty());
}

#[test]
fn every_built_deck_is_legal_and_keeps_its_style() {
    let b = bundle();
    let styles = ygo_data::Styles::load(&root().join("data/styles.json")).unwrap();
    // None ships now (2026-12-18): the built Toon deck broke the limits.
    let Ok(entries) = std::fs::read_dir(root().join("data/built")) else {
        return;
    };
    for e in entries {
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
    }
}

#[test]
fn the_sheep_token_loads_outside_the_536_cards() {
    let b = bundle();
    let sheep = b.cards.token(CardId(73915052)).expect("tokens.json loads");
    assert_eq!(sheep.name, "Sheep Token");
    assert_eq!(b.cards.get(sheep.made_by).unwrap().name, "Scapegoat");
    assert_eq!((sheep.level, sheep.atk, sheep.def), (1, 0, 0));
    assert!(!b.cards.contains(sheep.id), "never a deck card");
    assert_eq!(b.cards.len(), 536);
}

#[test]
fn a_token_must_have_its_own_id_and_a_maker_in_the_pool() {
    let b = bundle();
    let mut token = b.cards.token(CardId(73915052)).unwrap().clone();
    // The 536 cards without their Tokens.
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
    let casters = r#"{"name": "Casters", "deck": "owner_exodia_40.json", "theme": {"race": "Spellcaster", "min_monsters": 9}}"#;
    assert!(check(casters).is_ok());
    // The deck holds 9 Spellcasters.
    let too_many = casters.replace(r#""min_monsters": 9"#, r#""min_monsters": 10"#);
    assert!(
        matches!(check(&too_many), Err(DataError::InvalidStyle { ref style, .. }) if style == "Casters")
    );
    let both = casters.replace(
        r#""race": "Spellcaster""#,
        r#""race": "Spellcaster", "attribute": "DARK""#,
    );
    assert!(matches!(check(&both), Err(DataError::InvalidStyle { .. })));
    assert!(matches!(
        check(&format!("{casters}, {casters}")),
        Err(DataError::InvalidStyle { .. })
    ));
    let locked = |id: u32, count: usize| {
        format!(
            r#"{{"name": "Exodia", "deck": "owner_exodia_40.json", "locked": [{{"id": {id}, "count": {count}}}]}}"#
        )
    };
    assert!(
        check(&locked(33396948, 1)).is_ok(),
        "1 Exodia the Forbidden One"
    );
    assert!(matches!(
        check(&locked(33396948, 2)),
        Err(DataError::InvalidStyle { .. })
    ));
    assert!(matches!(
        check(&locked(33396948, 0)),
        Err(DataError::InvalidStyle { .. })
    ));
    assert!(matches!(
        check(&locked(1, 1)),
        Err(DataError::UnknownCard { .. })
    ));
    let missing = casters.replace("owner_exodia_40.json", "no_such_deck.json");
    assert!(matches!(check(&missing), Err(DataError::Io { .. })));
    let unknown_field = casters.replace(r#""name""#, r#""colour": "blue", "name""#);
    assert!(matches!(check(&unknown_field), Err(DataError::Json { .. })));
}
