//! The league's and the deck builder's games (`BotArena`): one outcome per
//! game, in game order, the same whatever the number of threads, and the
//! totals match the outcomes.

use ygo_cli::bots::Bots;
use ygo_cli::decks;
use ygo_cli::league::BotArena;
use ygo_deckbuilder::arena::{Arena, tally};
use ygo_engine::testing::{bundle, root};

#[test]
fn outcomes_come_in_game_order_whatever_the_threads() {
    let b = bundle();
    let bots = Bots::new(&b);
    let load = |f: &str| decks::load_legal(&root().join("data/decks").join(f), &b).unwrap();
    let (a, d) = (load("enemy_e3_removal.json"), load("owner_water_40.json"));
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
