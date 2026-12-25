//! The league's and the deck builder's games (`BotArena`): one outcome per
//! game, in game order, the same whatever the number of threads, and the
//! totals match the outcomes. A saved run goes on only with its own player.

use ygo_cli::bots::Bots;
use ygo_cli::league::{BotArena, player_id};
use ygo_cli::{build, decks, league};
use ygo_deckbuilder::arena::{Arena, tally};
use ygo_engine::testing::{bundle, pool_deck, root};

#[test]
fn outcomes_come_in_game_order_whatever_the_threads() {
    let b = bundle();
    let bots = Bots::new(&b);
    let a = decks::load_legal(&root().join("data/decks/owner_exodia_40.json"), &b).unwrap();
    let d = pool_deck(0);
    let arena = |threads| BotArena {
        bots: &bots,
        bot: "random",
        threads,
        max_turns: ygo_engine::GameSetup::DEFAULT_MAX_TURNS,
    };
    let one = arena(1).play_each(&a, &d, 12, 40).unwrap();
    let four = arena(4).play_each(&a, &d, 12, 40).unwrap();
    assert_eq!(one, four);
    assert_eq!(one.len(), 12);
    for (i, o) in one.iter().enumerate() {
        assert_eq!(o.a_first, i % 2 == 0, "A goes first in the even games");
        assert!(o.halves <= 2);
    }
    // Game i is the game played alone on seed 40 + i.
    let fifth = arena(1).play_each(&a, &d, 1, 44).unwrap();
    assert_eq!(fifth[0].halves, one[4].halves);
    assert_eq!(arena(4).play(&a, &d, 12, 40).unwrap(), tally(&one));
}

#[test]
fn a_saved_run_goes_on_only_with_its_player() {
    let dir = std::env::temp_dir().join(format!("ygo-player-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Another network file is another player, even under the same bot name.
    let (net, search) = (dir.join("net.bpk"), dir.join("search.bpk"));
    std::fs::write(&net, b"one network").unwrap();
    let first = player_id("network", &net, &search).unwrap();
    assert_eq!(first, player_id("network", &net, &search).unwrap());
    let path = format!("neural:{}", net.display());
    assert_ne!(first, player_id(&path, &net, &search).unwrap());
    std::fs::write(&net, b"two network").unwrap();
    let second = player_id("network", &net, &search).unwrap();
    assert_ne!(first, second);
    // The search bot plays with its own file once there is one.
    let shared = player_id("network-search", &net, &search).unwrap();
    std::fs::write(&search, b"a search network").unwrap();
    assert_ne!(shared, player_id("network-search", &net, &search).unwrap());

    let b = bundle();
    let bots = Bots::new(&b);
    let arena = BotArena {
        bots: &bots,
        bot: "random",
        threads: 1,
        max_turns: ygo_engine::GameSetup::DEFAULT_MAX_TURNS,
    };
    // No rounds: starting or resuming the files is what is checked.
    let run_league = |player: &str| {
        let opts = league::RunOptions {
            league: dir.join("league.json"),
            player: player.to_string(),
            generations: 0,
            settings: Default::default(),
            seed: 1,
            decks: root().join("data/decks"),
        };
        league::run(&arena, &b, opts).map_err(|e| e.to_string())
    };
    let run_build = |player: &str| {
        let opts = build::RunOptions {
            state: dir.join("build.json"),
            player: player.to_string(),
            styles: root().join("data/styles.json"),
            decks: root().join("data/decks"),
            only: Vec::new(),
            rounds: 0,
            max_minutes: None,
            seed: 1,
            settings: Default::default(),
        };
        build::run(&arena, &b, opts).map_err(|e| e.to_string())
    };
    for run in [
        &run_league as &dyn Fn(&str) -> Result<(), String>,
        &run_build,
    ] {
        run(&first).unwrap();
        run(&first).unwrap();
        assert!(run(&second).unwrap_err().contains("the run's player is"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
