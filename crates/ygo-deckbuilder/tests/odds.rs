//! Opening-hand odds equal a brute-force count over every hand.

use ygo_data::{CardId, Deck, DeckEntry};
use ygo_deckbuilder::odds::{Counts, counts, opening_odds};
use ygo_engine::testing::shared_from;

const FISH: u32 = 23771716; // 7 Colored Fish: Level 4, 1800 ATK, a beater
const ELF: u32 = 15025844; // Mystical Elf: Level 4, 800 ATK
const SKULL: u32 = 70781052; // Summoned Skull: Level 6, one Tribute
const MOTH: u32 = 14141448; // Great Moth: Level 8, cannot be Normal Summoned
const BLS: u32 = 5405694; // Black Luster Soldier: a Ritual monster
const POT: u32 = 55144522; // Pot of Greed: a Spell

fn deck(cards: &[(u32, usize)]) -> Deck {
    let mut d: Deck = serde_json::from_str(r#"{"schema_version":1,"name":"t"}"#).unwrap();
    d.main = cards
        .iter()
        .map(|&(id, count)| DeckEntry {
            id: CardId(id),
            name: None,
            count,
        })
        .collect();
    d
}

#[test]
fn cards_are_grouped_by_their_stats_and_scripts() {
    let shared = shared_from(ygo_cards::registry());
    let d = deck(&[
        (FISH, 1),
        (ELF, 1),
        (SKULL, 1),
        (MOTH, 1),
        (BLS, 1),
        (POT, 1),
    ]);
    let c = counts(&d, &shared);
    assert_eq!(
        c,
        Counts {
            cards: 6,
            monsters: 5,
            beaters: 1,
            tributes: 1
        }
    );
}

#[test]
fn odds_equal_a_count_of_every_hand() {
    let shared = shared_from(ygo_cards::registry());
    let cards = [
        (FISH, 3),
        (ELF, 2),
        (SKULL, 2),
        (MOTH, 1),
        (BLS, 1),
        (POT, 4),
    ];
    let d = deck(&cards);
    // One slot per card, grouped by the same rules, one card at a time.
    let slots: Vec<Counts> = cards
        .iter()
        .flat_map(|&(id, n)| std::iter::repeat_n(counts(&deck(&[(id, 1)]), &shared), n))
        .collect();
    for hand in 0..=6 {
        let (mut all, mut beater, mut no_monster, mut two) = (0u32, 0u32, 0u32, 0u32);
        for mask in 0u32..1 << slots.len() {
            if mask.count_ones() as usize != hand {
                continue;
            }
            let pick = |f: fn(&Counts) -> u64| {
                (0..slots.len())
                    .filter(|&i| mask >> i & 1 == 1)
                    .map(|i| f(&slots[i]))
                    .sum::<u64>()
            };
            all += 1;
            beater += u32::from(pick(|c| c.beaters) >= 1);
            no_monster += u32::from(pick(|c| c.monsters) == 0);
            two += u32::from(pick(|c| c.tributes) >= 2);
        }
        let o = opening_odds(&d, &shared, hand);
        let near = |x: f64, k: u32| (x - k as f64 / all as f64).abs() < 1e-12;
        assert!(near(o.beater, beater), "hand {hand}: beater {o:?}");
        assert!(
            near(o.no_monster, no_monster),
            "hand {hand}: no monster {o:?}"
        );
        assert!(near(o.two_tributes, two), "hand {hand}: two tributes {o:?}");
    }
}

#[test]
fn shipped_decks_have_odds_in_range() {
    let shared = shared_from(ygo_cards::registry());
    let hand = shared.rules.hand.opening_size;
    let dir = ygo_engine::testing::root().join("data/decks");
    for e in std::fs::read_dir(dir).unwrap() {
        let deck = Deck::load(&e.unwrap().path()).unwrap();
        let o = opening_odds(&deck, &shared, hand);
        for x in [o.beater, o.no_monster, o.two_tributes] {
            assert!((0.0..=1.0).contains(&x), "{}: {o:?}", deck.name);
        }
    }
}
