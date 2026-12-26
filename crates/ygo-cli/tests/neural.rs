//! The neural bots by name (`neural:<checkpoint>`,
//! `neural-search:<checkpoint>`): `ygo sim` loads a checkpoint and plays
//! whole games with it; a missing file is a clear error before the first
//! game.

use std::path::PathBuf;

use std::path::Path;

use ygo_ai::neural::{Device, Judge, Net, cpu};
use ygo_cli::bots::Bots;
use ygo_cli::decks;
use ygo_cli::sim::{self, SimOptions};
use ygo_cli::train::{self, Building, Gate, TrainOptions, Verdict, adopted, gate_pairs, schedule};
use ygo_data::Deck;
use ygo_deckbuilder::picks::pool::Pool;
use ygo_engine::PlayerId;
use ygo_engine::testing::{bundle, pool_deck, root, three_copies};

fn bots() -> Bots {
    Bots::new(&bundle())
}

#[test]
fn sim_plays_a_saved_network_by_name() {
    let path: PathBuf =
        std::env::temp_dir().join(format!("ygo-cli-neural-{}.bpk", std::process::id()));
    Net::new(&cpu()).save(&path).unwrap();
    let deck = pool_deck(0);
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
    let deck = pool_deck(0);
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
    let deck = pool_deck(0);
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

/// One generation on `decks`, small enough for a test.
fn small_run<'a>(decks: &'a [Deck], out: &'a Path, device: Device) -> TrainOptions<'a> {
    TrainOptions {
        decks,
        against: &[],
        keep_pieces: 0,
        keep_training: false,
        keep_playing: false,
        out,
        generations: 1,
        games: 2,
        buffer: 1,
        explore_turns: 2,
        hard_targets: false,
        gate_games: 4,
        patience: 0,
        gate_search: None,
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
            devices: vec![device],
            ..Default::default()
        },
        seed: 1,
        threads: 2,
        building: None,
    }
}

fn one_generation(name: &str, device: Device) {
    let b = bundle();
    let deck = pool_deck(0);
    // Paired against the Exodia deck under the bootstrap rule.
    let exodia = decks::load_legal(&root().join("data/decks/owner_exodia_40.json"), &b).unwrap();
    let out = std::env::temp_dir().join(format!("ygo-cli-train-{name}-{}", std::process::id()));
    let mut opts = small_run(std::slice::from_ref(&deck), &out, device);
    opts.against = std::slice::from_ref(&exodia);
    opts.keep_pieces = 1;
    let net = Net::new(&cpu());
    train::run(&bots(), net.clone(), net, false, &opts).unwrap();
    assert!(out.join("best.bpk").exists() && out.join("gen-1.bpk").exists());
    // In a pair of two decks the gate gives each network each deck.
    let best = out.join("best.bpk");
    let g = train::gate(&bots(), &best, &best, &[(&deck, &exodia)], 4, 9, 2, None).unwrap();
    assert_eq!(g.games, 4);
    // With search settings both networks search.
    let g = train::gate(
        &bots(),
        &best,
        &best,
        &[(&deck, &exodia)],
        4,
        9,
        2,
        Some(&opts.search),
    )
    .unwrap();
    assert_eq!(g.games, 4);
    std::fs::remove_dir_all(&out).ok();
}

/// One generation of playing and building together, and a second that goes
/// on from its files.
#[test]
fn a_joint_generation_saves_its_decks_and_can_be_resumed() {
    let b = bundle();
    let start = [pool_deck(0), pool_deck(1)];
    let out = std::env::temp_dir().join(format!("ygo-cli-joint-{}", std::process::id()));
    // The cards of the two decks only, so the test is quick.
    let few = three_copies(|c| start.iter().any(|d| d.in_main(c)));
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
    // This time from the player's own games, keeping its playing.
    opts.keep_playing = true;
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

// `keep_training`: with a gate that never promotes (no games), generation 2
// starts from generation 1 instead of the start, so only its network
// differs between the two runs; generation 1 and the best are the same.
#[test]
fn keep_training_builds_on_the_latest_candidate() {
    let deck = pool_deck(0);
    let start = Net::new(&cpu());
    let run = |keep_training: bool| {
        let out = std::env::temp_dir().join(format!(
            "ygo-cli-keep-{keep_training}-{}",
            std::process::id()
        ));
        let mut opts = small_run(std::slice::from_ref(&deck), &out, cpu());
        opts.keep_training = keep_training;
        opts.generations = 2;
        opts.gate_games = 0;
        opts.seed = 3;
        train::run(&bots(), start.clone(), start.clone(), false, &opts).unwrap();
        let read = |f: &str| std::fs::read(out.join(f)).unwrap();
        let files = (read("best.bpk"), read("gen-1.bpk"), read("gen-2.bpk"));
        std::fs::remove_dir_all(&out).ok();
        files
    };
    let (best, gen1, gen2) = run(false);
    let (best_k, gen1_k, gen2_k) = run(true);
    assert_eq!(best, best_k, "nothing was promoted in either run");
    assert_eq!(gen1, gen1_k, "generation 1 starts from the start in both");
    assert_ne!(gen2, gen2_k, "generation 2 starts from generation 1");
}

#[test]
fn the_schedule_covers_every_pair_evenly_and_alternates_who_goes_first() {
    // More pairs than games a generation: five generations cover each of
    // ten pairs twice, once with each player first.
    let mut seen = vec![[0u32; 2]; 10];
    for generation in 1..=5 {
        for (pair, first) in schedule(10, 4, generation, 7) {
            seen[pair][first.0 as usize] += 1;
        }
    }
    assert!(seen.iter().all(|s| *s == [1, 1]), "{seen:?}");
    // Fewer pairs than games: one generation plays each pair equally
    // often, half the games with each player first.
    let one = schedule(144, 576, 1, 1);
    for pair in 0..144 {
        let firsts: Vec<PlayerId> = one.iter().filter(|g| g.0 == pair).map(|g| g.1).collect();
        assert_eq!(firsts.len(), 4);
        assert_eq!(firsts.iter().filter(|f| f.0 == 0).count(), 2);
    }
    // The order is seeded: games in a row come from different decks.
    assert_eq!(schedule(144, 576, 1, 1), one);
    assert_ne!(schedule(144, 576, 1, 2), one);
    assert_ne!(one[..3].iter().map(|g| g.0).collect::<Vec<_>>(), [0, 1, 2]);
}

#[test]
fn the_gate_plays_a_fixed_spread_of_pairs_when_there_are_too_many() {
    let decks: Vec<Deck> = (0..40).map(pool_deck).collect();
    let pairs: Vec<(&Deck, &Deck)> = decks
        .iter()
        .flat_map(|a| decks.iter().map(move |b| (a, b)))
        .collect();
    // 2,000 games on 4 threads: at least 16 games a pair, so 125 pairs.
    let some = gate_pairs(&pairs, 2000, 4);
    assert_eq!(some.len(), 125);
    assert_eq!(
        some.len(),
        some.iter()
            .map(|&(a, b)| (a.name.clone(), b.name.clone()))
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    );
    let few = &pairs[..100];
    assert_eq!(
        gate_pairs(few, 2000, 4).len(),
        100,
        "few pairs: all of them"
    );
    assert_eq!(
        gate_pairs(&pairs, 2000, 4).len(),
        some.len(),
        "the same every call"
    );
}

// `patience`: a gate without games never promotes, so with patience 1 the
// run stops after its first generation.
#[test]
fn patience_stops_after_that_many_failed_gates() {
    let deck = pool_deck(0);
    let out = std::env::temp_dir().join(format!("ygo-cli-patience-{}", std::process::id()));
    let mut opts = small_run(std::slice::from_ref(&deck), &out, cpu());
    opts.generations = 3;
    opts.gate_games = 0;
    opts.patience = 1;
    opts.seed = 5;
    let net = Net::new(&cpu());
    train::run(&bots(), net.clone(), net, false, &opts).unwrap();
    assert!(out.join("gen-1.bpk").exists());
    assert!(
        !out.join("gen-2.bpk").exists(),
        "stopped after one failed gate"
    );
    std::fs::remove_dir_all(&out).ok();
}
