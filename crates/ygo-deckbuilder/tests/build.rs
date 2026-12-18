//! The run: a better deck is kept, an equal one refused, and a resumed run
//! equals a straight one. The arena is a quick stand-in for games: a deck's
//! chance grows with its beaters, and each game's luck depends only on its
//! seed, so two decks on the same seeds get paired results, as real games
//! nearly do.

use ygo_data::{CardDb, Deck, Style, Styles, Theme};
use ygo_deckbuilder::arena::{Arena, Outcome};
use ygo_deckbuilder::build::{Build, Settings};
use ygo_deckbuilder::mix;
use ygo_engine::testing::{bundle, pool_deck, root};

/// Each beater (Level 4 or lower, 1,600 ATK or more) is worth `points`.
struct Beaters<'a> {
    cards: &'a CardDb,
    points: i64,
}

impl Beaters<'_> {
    fn count(&self, deck: &Deck) -> i64 {
        deck.main
            .iter()
            .filter(|e| {
                self.cards.get(e.id).is_some_and(|c| {
                    c.card_type.is_monster()
                        && c.level.is_some_and(|l| l <= 4)
                        && c.atk.is_some_and(|a| a >= 1600)
                })
            })
            .map(|e| e.count as i64)
            .sum()
    }
}

impl Arena for Beaters<'_> {
    fn play_each(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Vec<Outcome>, String> {
        let p = (50 + self.points * (self.count(a) - self.count(b))).clamp(5, 95);
        Ok((0..games)
            .map(|i| Outcome {
                a_first: i % 2 == 0,
                halves: if (mix(seed.wrapping_add(u64::from(i))) % 100) < p as u64 {
                    2
                } else {
                    0
                },
            })
            .collect())
    }
}

/// A style and its starting deck: the shipped `Exodia`, or one made here
/// on a deck from the pool: `Theme` keeps pool part 0's DARK monsters,
/// `Locked` keeps pool part 1's first five cards.
fn lane(name: &str, cards: &CardDb) -> (Style, Deck) {
    let made = |deck: Deck, theme, locked| {
        let style = Style {
            name: name.into(),
            deck: String::new(),
            theme,
            locked,
        };
        (style, deck)
    };
    match name {
        "Theme" => {
            let deck = pool_deck(0);
            let mut theme = Theme {
                attribute: Some("DARK".into()),
                race: None,
                min_monsters: 0,
            };
            theme.min_monsters = theme.monsters(&deck, cards);
            assert!(theme.min_monsters > 0, "pool part 0 holds DARK monsters");
            made(deck, Some(theme), Vec::new())
        }
        "Locked" => {
            let deck = pool_deck(1);
            let locked = deck.main[..5].to_vec();
            made(deck, None, locked)
        }
        _ => {
            let styles = Styles::load(&root().join("data/styles.json")).unwrap();
            let s = styles.styles.into_iter().find(|s| s.name == name).unwrap();
            let d = Deck::load(&root().join("data/decks").join(&s.deck)).unwrap();
            (s, d)
        }
    }
}

fn build(names: &[&str], settings: Settings, seed: u64) -> Build {
    let b = bundle();
    let lanes = names.iter().map(|n| lane(n, &b.cards)).collect();
    let gauntlet = (2..5).map(pool_deck).collect();
    Build::new(lanes, gauntlet, settings, seed).unwrap()
}

fn small() -> Settings {
    Settings {
        candidates: 4,
        max_swaps: 2,
        race: [2, 4],
        finalists: 2,
        look_games: 4,
        looks: 2,
        z: 2.361,
    }
}

#[test]
fn a_better_deck_is_kept_and_only_a_better_one() {
    let b = bundle();
    let arena = Beaters {
        cards: &b.cards,
        points: 10,
    };
    let mut run = build(&["Locked"], Settings::default(), 1);
    let mut kept = 0;
    for _ in 0..8 {
        let before = arena.count(&run.lanes[0].deck);
        let round = run.run_round(0, &arena, &b).unwrap().clone();
        let after = arena.count(&run.lanes[0].deck);
        assert!(round.candidates >= 2);
        if round.kept {
            kept += 1;
            assert!(after > before, "kept a deck no better: {before} → {after}");
            assert!(!round.swaps.is_empty());
        } else {
            assert_eq!(after, before);
        }
        let style = &run.lanes[0].style;
        assert_eq!(style.broken(&run.lanes[0].deck, &b.cards), None);
    }
    assert!(kept >= 1, "8 rounds found no better deck");
}

#[test]
fn a_deck_no_better_is_refused() {
    let b = bundle();
    let arena = Beaters {
        cards: &b.cards,
        points: 0,
    };
    let mut run = build(&["Theme"], small(), 2);
    let start = run.lanes[0].deck.clone();
    for _ in 0..4 {
        let round = run.run_round(0, &arena, &b).unwrap();
        assert!(!round.kept);
        assert_eq!(
            round.looks.len(),
            small().looks,
            "undecided until the last look"
        );
    }
    assert_eq!(run.lanes[0].deck, start);
}

#[test]
fn lanes_take_turns() {
    let run = build(&["Theme", "Locked", "Exodia"], small(), 3);
    assert_eq!(run.next_lane(&[]), Some(0));
    assert_eq!(run.next_lane(&[2, 1]), Some(1));
    let b = bundle();
    let arena = Beaters {
        cards: &b.cards,
        points: 10,
    };
    let mut run = run;
    run.run_round(0, &arena, &b).unwrap();
    assert_eq!(run.next_lane(&[]), Some(1));
    assert_eq!(run.next_lane(&[0]), Some(0));
}

#[test]
fn a_resumed_run_equals_a_straight_run() {
    let b = bundle();
    let arena = Beaters {
        cards: &b.cards,
        points: 10,
    };
    let names = ["Theme", "Exodia"];
    let mut straight = build(&names, small(), 4);
    for _ in 0..6 {
        let lane = straight.next_lane(&[]).unwrap();
        straight.run_round(lane, &arena, &b).unwrap();
    }
    let dir = std::env::temp_dir().join(format!("ygo-build-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");
    let mut resumed = build(&names, small(), 4);
    for _ in 0..3 {
        let lane = resumed.next_lane(&[]).unwrap();
        resumed.run_round(lane, &arena, &b).unwrap();
    }
    resumed.save(&path).unwrap();
    let mut resumed = Build::load(&path).unwrap();
    for _ in 0..3 {
        let lane = resumed.next_lane(&[]).unwrap();
        resumed.run_round(lane, &arena, &b).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(resumed, straight);
}

#[test]
fn a_state_from_another_version_is_refused() {
    let mut run = build(&["Theme"], small(), 5);
    run.schema_version = 99;
    let dir = std::env::temp_dir().join(format!("ygo-build-v-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");
    run.save(&path).unwrap();
    let err = Build::load(&path).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(err.contains("99") && err.contains("reads 1"), "{err}");
}

#[test]
fn bad_settings_are_refused() {
    let (s, d) = lane("Exodia", &bundle().cards);
    let zero = Settings {
        candidates: 0,
        ..Settings::default()
    };
    assert!(Build::new(vec![(s.clone(), d.clone())], vec![d.clone()], zero, 0).is_err());
    let one_game = Settings {
        look_games: 1,
        ..Settings::default()
    };
    assert!(Build::new(vec![(s, d.clone())], vec![d], one_game, 0).is_err());
}
