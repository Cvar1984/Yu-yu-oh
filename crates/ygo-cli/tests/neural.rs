//! The neural bots by name (`neural:<checkpoint>`,
//! `neural-search:<checkpoint>`): `ygo sim` loads a checkpoint and plays
//! whole games with it; a missing file is a clear error before the first
//! game.

use std::path::PathBuf;

use ygo_ai::neural::{Judge, Net, cpu};
use ygo_cli::bots::Bots;
use ygo_cli::decks;
use ygo_cli::sim::{self, SimOptions};
use ygo_cli::train::{self, Building, Gate, Verdict, adopted};
use ygo_data::Collection;
use ygo_deckbuilder::pool::Pool;
use ygo_engine::testing::{bundle, root};

fn bots() -> Bots {
    Bots::new(&bundle())
}

#[test]
fn sim_plays_a_saved_network_by_name() {
    let path: PathBuf =
        std::env::temp_dir().join(format!("ygo-cli-neural-{}.bpk", std::process::id()));
    Net::new(&cpu()).save(&path).unwrap();
    let b = bundle();
    let deck = decks::load_legal(&root().join("data/decks/enemy_e3_removal.json"), &b).unwrap();
    let name = format!("neural:{}", path.display());
    let opts = SimOptions {
        deck_a: &deck,
        deck_b: &deck,
        bot_a: &name,
        bot_b: "random",
        games: 4,
        seed: 1,
        max_turns: ygo_engine::GameSetup::DEFAULT_MAX_TURNS,
        record_dir: None,
        threads: 2,
    };
    let tally = sim::run(&bots(), &opts).unwrap();
    std::fs::remove_file(&path).ok();
    let games: u32 = tally.by_first.iter().flatten().sum();
    assert_eq!(games, 4);

    let missing = SimOptions {
        bot_a: "neural:/no/such/checkpoint.bpk",
        ..opts
    };
    let err = sim::run(&bots(), &missing).unwrap_err().to_string();
    assert!(err.contains("/no/such/checkpoint.bpk"), "{err}");
}

#[test]
fn sim_plays_the_network_guided_search_bot_by_name() {
    let path: PathBuf =
        std::env::temp_dir().join(format!("ygo-cli-nsearch-{}.bpk", std::process::id()));
    Net::new(&cpu()).save(&path).unwrap();
    let b = bundle();
    let deck = decks::load_legal(&root().join("data/decks/enemy_e3_removal.json"), &b).unwrap();
    let name = format!("neural-search:{}", path.display());
    let mut bots = bots();
    bots.mcts.iterations = 5;
    let opts = SimOptions {
        deck_a: &deck,
        deck_b: &deck,
        bot_a: &name,
        bot_b: "random",
        games: 2,
        seed: 1,
        max_turns: ygo_engine::GameSetup::DEFAULT_MAX_TURNS,
        record_dir: None,
        threads: 2,
    };
    let tally = sim::run(&bots, &opts).unwrap();
    std::fs::remove_file(&path).ok();
    let games: u32 = tally.by_first.iter().flatten().sum();
    assert_eq!(games, 2);
}

#[test]
fn the_shipped_network_plays_by_the_name_network() {
    let b = bundle();
    let deck = decks::load_legal(&root().join("data/decks/enemy_e3_removal.json"), &b).unwrap();
    let opts = SimOptions {
        deck_a: &deck,
        deck_b: &deck,
        bot_a: "network",
        bot_b: "random",
        games: 2,
        seed: 1,
        max_turns: ygo_engine::GameSetup::DEFAULT_MAX_TURNS,
        record_dir: None,
        threads: 2,
    };
    // Without a network file the name is a clear error.
    let err = sim::run(&bots(), &opts).unwrap_err().to_string();
    assert!(err.contains("no network is loaded"), "{err}");
    let mut bots = bots();
    let net = Net::load(&root().join("data/networks/best.bpk"), &cpu()).unwrap();
    bots.network = Some(Judge::from(&net));
    let tally = sim::run(&bots, &opts).unwrap();
    assert_eq!(tally.by_first.iter().flatten().sum::<u32>(), 2);
}

#[test]
fn a_training_generation_saves_a_candidate_and_gates_it() {
    one_generation("cpu", cpu());
}

/// The same generation trained on the GPU, by hand on a machine with one:
/// `cargo test -p ygo-cli --features cuda -- --ignored`.
#[cfg(feature = "cuda")]
#[test]
#[ignore = "needs an NVIDIA GPU"]
fn a_training_generation_runs_on_the_gpu() {
    one_generation("cuda", ygo_ai::neural::device("cuda").unwrap());
}

/// Two decks to play, and one generation small enough for a test.
fn small_run<'a>(
    decks: &'a [ygo_data::Deck],
    out: &'a std::path::Path,
    device: ygo_ai::neural::Device,
) -> ygo_cli::train::TrainOptions<'a> {
    ygo_cli::train::TrainOptions {
        decks,
        out,
        generations: 1,
        games: 2,
        buffer: 1,
        explore_turns: 2,
        hard_targets: false,
        gate_games: 4,
        search: ygo_ai::mcts::MctsSettings {
            iterations: 3,
            ..Default::default()
        },
        train: ygo_train::imitation::Options {
            epochs: 1,
            batch: 16,
            holdout: 0,
            pool: 32,
            pick_batch: 4,
            device,
            ..Default::default()
        },
        seed: 1,
        threads: 2,
        building: None,
    }
}

fn one_generation(name: &str, device: ygo_ai::neural::Device) {
    let b = bundle();
    let deck = decks::load_legal(&root().join("data/decks/enemy_e3_removal.json"), &b).unwrap();
    let out = std::env::temp_dir().join(format!("ygo-cli-train-{name}-{}", std::process::id()));
    let opts = small_run(std::slice::from_ref(&deck), &out, device);
    let net = Net::new(&cpu());
    train::run(&bots(), net.clone(), net, false, &opts).unwrap();
    assert!(out.join("best.bpk").exists() && out.join("gen-1.bpk").exists());
    std::fs::remove_dir_all(&out).ok();
}

/// One generation of playing and building together, and a second that goes
/// on from its files.
#[test]
fn a_joint_generation_saves_its_decks_and_can_be_resumed() {
    let b = bundle();
    let load = |name: &str| decks::load_legal(&root().join("data/decks").join(name), &b).unwrap();
    let start = [load("enemy_e3_removal.json"), load("save_a_tuned_40.json")];
    let out = std::env::temp_dir().join(format!("ygo-cli-joint-{}", std::process::id()));
    // The cards of the two decks only, so the test is quick.
    let mut few = Collection::load(&root().join("data/collection.json")).unwrap();
    few.cards.retain_mut(|c| {
        c.copies = 3;
        start.iter().any(|d| d.in_main(c.id))
    });
    let bots = bots();
    let mut opts = small_run(&start, &out, cpu());
    opts.gate_games = 2;
    opts.search.iterations = 2;
    opts.building = Some(Building {
        proposals: 1,
        games: 1,
        teach: 2,
        parts: 2,
        gate_decks: 1,
        ..Building::new(
            Pool::new(&b, bots.shared.clone(), Some(&few)),
            &start[..1],
            &start,
        )
    });
    let net = Net::new(&cpu());
    let trained = train::run(&bots, net.clone(), net, false, &opts).unwrap();
    let saved = train::saved_decks(&out);
    assert_eq!(saved.len(), 2, "the two that teach");
    for path in &saved {
        decks::load_legal(path, &b).unwrap();
    }
    let player = Net::load(&out.join("player.bpk"), &cpu()).unwrap();
    // Playing alone this time: it is the files that matter.
    opts.building = None;
    opts.games = 1;
    train::run(&bots, trained, player, true, &opts).unwrap();
    assert!(out.join("gen-2.bpk").exists(), "generations count on");
    std::fs::remove_dir_all(&out).ok();
}

/// A candidate replaces the network when its whole interval lies above
/// the other's at one job, and not below it at the other.
#[test]
fn a_candidate_must_be_better_at_one_job_and_not_worse_at_the_other() {
    use Verdict::{Better, Same, Worse};
    let gate = |score, half| {
        Gate {
            score,
            half,
            games: 2000,
        }
        .verdict()
    };
    assert_eq!(gate(0.53, 0.022), Better);
    assert_eq!(gate(0.52, 0.022), Same);
    assert_eq!(gate(0.45, 0.022), Worse);
    for (playing, building, expected) in [
        (Better, Same, true),
        (Same, Better, true),
        (Better, Better, true),
        (Same, Same, false),
        (Better, Worse, false),
        (Worse, Better, false),
    ] {
        assert_eq!(
            adopted(playing, building),
            expected,
            "{playing:?} {building:?}"
        );
    }
}
