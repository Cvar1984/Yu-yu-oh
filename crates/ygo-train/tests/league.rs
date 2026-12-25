//! The league (M7) with the random bot: agents are legal, fixed decks
//! never change or leave, every lineage keeps a living agent, and a league
//! stopped and resumed is the same as one run straight through.

use std::sync::Arc;

use ygo_ai::{Player, RandomPlayer, play_game};
use ygo_data::{Deck, check_deck};
use ygo_deckbuilder::arena::{Arena, Outcome};
use ygo_engine::testing::{bundle, pool_deck, root, shared_from};
use ygo_engine::{DeckList, GameResult, GameSetup, PlayerId, Shared, WinReason};
use ygo_train::league::{Kind, League, Settings};

struct RandomArena {
    shared: Arc<Shared>,
}

/// Games of the random bot: game `i` on seed `seed + i`, `a` first in the
/// even-numbered ones.
fn random_games(
    shared: &Arc<Shared>,
    a: &Deck,
    b: &Deck,
    games: u32,
    seed: u64,
) -> Result<Vec<Outcome>, String> {
    (0..games)
        .map(|i| {
            let mut setup = GameSetup::new(
                [DeckList::from(a), DeckList::from(b)],
                seed.wrapping_add(u64::from(i)),
            );
            setup.first_player = Some(PlayerId((i % 2) as u8));
            let mut pa = RandomPlayer::new(setup.seed ^ 0xA);
            let mut pb = RandomPlayer::new(setup.seed ^ 0xB);
            let mut players: [&mut dyn Player; 2] = [&mut pa, &mut pb];
            let (_, record) = play_game(
                shared.clone(),
                &setup,
                &mut players,
                ["a".into(), "b".into()],
            )
            .map_err(|e| e.to_string())?;
            let halves = match record.result.expect("a finished game") {
                GameResult::Win {
                    reason: WinReason::DeckOut,
                    ..
                }
                | GameResult::Draw { .. } => 1,
                GameResult::Win { winner, .. } => 2 * u8::from(winner == PlayerId(0)),
            };
            Ok(Outcome {
                a_first: i % 2 == 0,
                halves,
            })
        })
        .collect()
}

impl Arena for RandomArena {
    fn play_each(&self, a: &Deck, b: &Deck, games: u32, seed: u64) -> Result<Vec<Outcome>, String> {
        random_games(&self.shared, a, b, games, seed)
    }
}

/// The fixed decks: the shipped Exodia deck and three made from the pool.
fn shipped() -> Vec<(String, Deck)> {
    let exodia = Deck::load(&root().join("data/decks/owner_exodia_40.json")).unwrap();
    let mut decks = vec![("owner_exodia_40".to_string(), exodia)];
    decks.extend((0..3).map(|part| (format!("pool_{part}"), pool_deck(part))));
    decks
}

fn small() -> Settings {
    Settings {
        games: 2,
        population: 5,
        hall_size: 3,
        eliminated: 2,
        exploiter_candidates: 2,
        exploiter_games: 2,
        max_exploiters: 1,
        lineage_quota: 0,
    }
}

fn legal(deck: &Deck, b: &ygo_data::Bundle) -> bool {
    check_deck(deck, &b.cards, &b.banlist, &b.rules, None).is_empty()
}

#[test]
fn a_league_keeps_its_rules_over_generations() {
    let b = bundle();
    let arena = RandomArena {
        shared: shared_from(ygo_cards::registry()),
    };
    let decks = shipped();
    let mut league = League::new(decks.clone(), small(), 11, &b);
    assert_eq!(league.agents.len(), decks.len() + 5);
    for _ in 0..4 {
        let note = league.run_generation(&arena, &b).unwrap();
        assert!(note.games > 0);
        // Fixed decks: all alive, unchanged.
        for (i, (lineage, deck)) in decks.iter().enumerate() {
            let a = &league.agents[i];
            assert_eq!(
                (a.kind, &a.lineage, &a.deck, a.alive()),
                (Kind::Fixed, lineage, deck, true)
            );
        }
        // The population is full again, every deck legal.
        assert_eq!(
            league
                .alive()
                .filter(|a| a.kind == Kind::Population)
                .count(),
            5
        );
        // At most one exploiter outside the hall, which nobody leaves.
        assert!(
            league
                .alive()
                .filter(|a| a.kind == Kind::Exploiter && !league.hall.contains(&a.id))
                .count()
                <= 1
        );
        for a in league.alive() {
            assert!(legal(&a.deck, &b), "{}", a.name());
        }
        // The two weakest population agents left, two mutants were born.
        let left_population = note
            .eliminated
            .iter()
            .filter(|&&id| league.agents[id as usize].kind == Kind::Population)
            .count();
        assert_eq!((left_population, note.born.len()), (2, 2), "{note:?}");
        for &id in &note.eliminated {
            assert!(!league.hall.contains(&id), "a hall member never leaves");
        }
        // The hall holds only non-fixed agents.
        assert!(
            league
                .hall
                .iter()
                .all(|&id| league.agents[id as usize].kind != Kind::Fixed)
        );
        // Every living pair has played, once.
        let alive: Vec<u32> = league.alive().map(|a| a.id).collect();
        let played = |x: u32, y: u32| {
            league
                .pairs
                .iter()
                .filter(|p| (p.a, p.b) == (x.min(y), x.max(y)))
                .count()
        };
        for (i, &x) in alive.iter().enumerate() {
            for &y in &alive[i + 1..] {
                let born_now = note.born.contains(&x)
                    || note.born.contains(&y)
                    || note.exploiter == Some(x)
                    || note.exploiter == Some(y);
                assert_eq!(played(x, y), usize::from(!born_now), "{x} against {y}");
            }
        }
    }
    let table = league.render_table();
    assert_eq!(table.lines().count(), 2 + league.alive().count());
}

#[test]
fn a_resumed_league_is_the_same_as_one_run_straight_through() {
    let b = bundle();
    let arena = RandomArena {
        shared: shared_from(ygo_cards::registry()),
    };
    let mut straight = League::new(shipped(), small(), 23, &b);
    for _ in 0..3 {
        straight.run_generation(&arena, &b).unwrap();
    }
    let dir = std::env::temp_dir().join(format!("ygo-league-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("league.json");
    let mut resumed = League::new(shipped(), small(), 23, &b);
    resumed.run_generation(&arena, &b).unwrap();
    resumed.save(&path).unwrap();
    let mut resumed = League::load(&path).unwrap();
    for _ in 0..2 {
        resumed.run_generation(&arena, &b).unwrap();
        resumed.save(&path).unwrap();
        resumed = League::load(&path).unwrap();
    }
    assert_eq!(resumed.generation, 3);
    assert_eq!(
        serde_json::to_string(&resumed).unwrap(),
        serde_json::to_string(&straight).unwrap()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Owner, 2026-11-29: every style keeps evolving. With a lineage quota and
/// two agents a lineage, no lineage ever loses its last population agent,
/// and each agent that leaves is replaced by a mutant of its own lineage.
#[test]
fn a_lineage_quota_keeps_every_style_evolving() {
    let b = bundle();
    let arena = RandomArena {
        shared: shared_from(ygo_cards::registry()),
    };
    let decks = shipped();
    let settings = Settings {
        population: 2 * decks.len(),
        lineage_quota: 1,
        ..small()
    };
    let mut league = League::new(decks.clone(), settings, 5, &b);
    for _ in 0..4 {
        let note = league.run_generation(&arena, &b).unwrap();
        for (lineage, _) in &decks {
            assert!(
                league
                    .alive()
                    .any(|a| a.kind == Kind::Population && &a.lineage == lineage),
                "{lineage} kept a living population agent"
            );
        }
        let left: Vec<&str> = note
            .eliminated
            .iter()
            .filter(|&&id| league.agents[id as usize].kind == Kind::Population)
            .map(|&id| league.agents[id as usize].lineage.as_str())
            .collect();
        let born: Vec<&str> = note
            .born
            .iter()
            .map(|&id| league.agents[id as usize].lineage.as_str())
            .collect();
        assert_eq!(left, born, "each leaver replaced within its lineage");
        assert_eq!(left.len(), 2, "{note:?}");
        assert_eq!(
            league
                .alive()
                .filter(|a| a.kind == Kind::Population)
                .count(),
            2 * decks.len()
        );
    }
    // An M7 league file has no quota field: it reads as 0, the old rule.
    let mut json: serde_json::Value = serde_json::to_value(&league).unwrap();
    json["settings"]
        .as_object_mut()
        .unwrap()
        .remove("lineage_quota");
    let old: League = serde_json::from_value(json).unwrap();
    assert_eq!(old.settings.lineage_quota, 0);
}
