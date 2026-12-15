//! The run: a better deck is kept, an equal one refused, and a resumed run
//! equals a straight one. The arena is a quick stand-in for games: a deck's
//! chance grows with its beaters, and each game's luck depends only on its
//! seed, so two decks on the same seeds get paired results, as real games
//! nearly do.

use ygo_data::{CardDb, Deck, Styles};
use ygo_deckbuilder::arena::{Arena, Outcome};
use ygo_deckbuilder::build::{Build, Settings};
use ygo_deckbuilder::mix;
use ygo_engine::testing::{bundle, root};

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

fn styles() -> Styles {
    Styles::load(&root().join("data/styles.json")).unwrap()
}

fn deck(file: &str) -> Deck {
    Deck::load(&root().join("data/decks").join(file)).unwrap()
}

fn build(names: &[&str], settings: Settings, seed: u64) -> Build {
    let styles = styles();
    let lanes = names
        .iter()
        .map(|n| {
            let s = styles.styles.iter().find(|s| s.name == *n).unwrap().clone();
            let d = deck(&s.deck);
            (s, d)
        })
        .collect();
    let gauntlet = [
        "enemy_e3_removal.json",
        "enemy_e4_big_beatdown.json",
        "owner_water_40.json",
    ]
    .map(deck)
    .into();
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
    let mut run = build(&["E3 Removal"], Settings::default(), 1);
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
    let mut run = build(&["WATER"], small(), 2);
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
    let run = build(&["WATER", "E3 Removal", "Exodia"], small(), 3);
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
    let names = ["WATER", "Exodia"];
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
    let mut run = build(&["WATER"], small(), 5);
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
    let styles = styles();
    let s = styles.styles[0].clone();
    let d = deck(&s.deck);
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
