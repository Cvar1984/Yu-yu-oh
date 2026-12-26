//! The neural network and bot (`ygo_ai::neural`, M6 step 3): an untrained
//! bot plays whole games with legal actions, a padded batch gives what one
//! decision at a time gives, checkpoints round-trip, and training lowers
//! the loss.
#![cfg(feature = "neural")]

use burn::nn::loss::CrossEntropyLossConfig;
use burn::optim::{AdamConfig, GradientsParams};
use burn::prelude::*;
use ygo_ai::encode::{Decision, Encoded, decision, encode_pick};
use ygo_ai::mcts::{MctsPlayer, MctsSettings};
use ygo_ai::neural::{Inputs, Judge, Net, NeuralPlayer, Widths, cpu};
use ygo_ai::{DRAW, Player, RandomPlayer};
use ygo_engine::testing::{pool_list, shared_from};
use ygo_engine::{Action, Game, GameSetup, PlayerView};

fn new_game(seed: u64) -> Game {
    let decks = [pool_list(0), pool_list(2)];
    Game::new(
        shared_from(ygo_cards::registry()),
        &GameSetup::new(decks, seed),
    )
    .unwrap()
}

/// The first `n` decisions of a random game.
fn short_decisions(seed: u64, n: usize) -> Vec<Decision> {
    let mut g = new_game(seed);
    let mut bot = RandomPlayer::new(seed);
    let mut out = Vec::new();
    while let Some(view) = PlayerView::new(&g) {
        if out.len() == n {
            break;
        }
        out.push(decision(&view));
        let a = bot.choose(&view);
        g.apply(&a).unwrap();
    }
    out
}

/// The same, as the numbers a network trains on.
fn decisions(seed: u64, n: usize) -> Vec<Encoded> {
    let shared = shared_from(ygo_cards::registry());
    let all = short_decisions(seed, n);
    all.iter().map(|d| d.full(&shared)).collect()
}

fn floats<const D: usize>(t: Tensor<D>) -> Vec<f32> {
    t.into_data().try_to_vec::<f32>().unwrap()
}

#[test]
fn an_untrained_bot_plays_whole_games() {
    let net = Net::new(&cpu());
    for seed in 0..3 {
        let mut g = new_game(seed);
        let mut players: [Box<dyn Player>; 2] = [
            Box::new(NeuralPlayer::new(Judge::from(&net), 1.0, seed)),
            Box::new(RandomPlayer::new(seed)),
        ];
        let mut decisions = 0;
        while let Some(view) = PlayerView::new(&g) {
            let a = players[view.player().index()].choose(&view);
            g.apply(&a).expect("the neural bot picks a legal action");
            decisions += 1;
        }
        assert!(g.result().is_some() && decisions > 20);
    }
}

#[test]
fn a_padded_batch_gives_what_one_decision_at_a_time_gives() {
    let device = cpu();
    let net = Net::new(&device);
    // Decisions of different sizes: cards, actions and lingering effects.
    let batch: Vec<Encoded> = decisions(5, 60).into_iter().step_by(7).collect();
    assert!(batch.len() >= 8);
    let (logits, values) = net.forward(&Inputs::new(&batch, &device));
    let width = logits.dims()[1];
    let (logits, values) = (floats(logits), floats(values));
    for (i, e) in batch.iter().enumerate() {
        let (one, value) = net.forward(&Inputs::new(std::slice::from_ref(e), &device));
        let one = floats(one);
        for (j, x) in one.iter().enumerate().take(e.action_count()) {
            let y = logits[i * width + j];
            assert!((x - y).abs() < 1e-4, "decision {i} action {j}: {x} vs {y}");
        }
        let v = floats(value)[0];
        assert!(
            (v - values[i]).abs() < 1e-4,
            "decision {i} value: {v} vs {}",
            values[i]
        );
    }
}

/// The bots' evaluator is the network: the same answers at every width,
/// with cards it has seen and without, for deck picks as well.
#[test]
fn the_judge_gives_what_the_network_gives() {
    let device = cpu();
    let shared = shared_from(ygo_cards::registry());
    let deck = pool_list(3).main;
    let mut all = short_decisions(5, 150);
    all.extend(short_decisions(6, 150));
    assert!(all.iter().any(|d| !d.lingering.is_empty()));
    all.push(encode_pick(&shared, &deck[..9], &deck[9..30]));
    all.push(encode_pick(&shared, &[], &deck[..5]));
    all.push(encode_pick(&shared, &deck, &[]));
    for w in Widths::ALL {
        let net = Net::with_widths(&device, w);
        let mut judge = Judge::from(&net);
        for d in &all {
            let (logits, value) = judge.judge(d, &shared);
            assert_eq!(logits.len(), d.action_count());
            let same = (logits.clone(), value);
            assert_eq!(same, judge.judge(d, &shared), "a kept answer");
            assert_eq!(same, judge.clone().judge(d, &shared), "memory");
            let (want, v) = net.forward(&Inputs::new(&[d.full(&shared)], &device));
            for (a, b) in logits.iter().zip(floats(want)) {
                assert!((a - b).abs() < 1e-4, "{a} vs {b}");
            }
            assert!((value - floats(v)[0]).abs() < 1e-4);
        }
    }
}

#[test]
fn a_checkpoint_round_trips() {
    let device = cpu();
    let net = Net::new(&device);
    let path = std::env::temp_dir().join(format!("ygo-neural-{}.bpk", std::process::id()));
    net.save(&path).unwrap();
    let loaded = Net::load(&path, &device).unwrap();
    std::fs::remove_file(&path).ok();
    let batch = decisions(9, 12);
    let x = Inputs::new(&batch, &device);
    let (a, b) = (net.forward(&x), loaded.forward(&x));
    assert_eq!(floats(a.0), floats(b.0));
    assert_eq!(floats(a.1), floats(b.1));
    assert!(Net::load(std::path::Path::new("/no/such/checkpoint.bpk"), &device).is_err());
}

#[test]
fn training_lowers_the_loss() {
    let device = cpu().autodiff();
    let mut net = Net::new(&device);
    let batch = decisions(11, 32);
    let x = Inputs::new(&batch, &device);
    // A fixed target: always the last legal action, and a win.
    let targets: Vec<i64> = batch.iter().map(|e| e.action_count() as i64 - 1).collect();
    let n = batch.len();
    let target = Tensor::<1, Int>::from_data(TensorData::new(targets, vec![n]), &device);
    let wins = Tensor::<1>::ones([n], &device);
    let ce = CrossEntropyLossConfig::new().init(&device);
    let loss = |net: &Net| {
        let (logits, value) = net.forward(&x);
        ce.forward(logits, target.clone()) + (value - wins.clone()).powf_scalar(2.0).mean()
    };
    let before = loss(&net).into_scalar::<f32>();
    let mut opt = AdamConfig::new().init();
    for _ in 0..30 {
        let grads = GradientsParams::from_grads(loss(&net).backward(), &net);
        net = opt.step(1e-3, net, grads);
    }
    let after = loss(&net).into_scalar::<f32>();
    assert!(after < before * 0.5, "loss {before} -> {after}");
}

#[test]
fn the_network_search_is_repeatable_legal_and_counts_its_visits() {
    let net = Net::new(&cpu());
    let settings = MctsSettings {
        iterations: 12,
        ..MctsSettings::default()
    };
    let search = |seed| {
        MctsPlayer::new(
            NeuralPlayer::new(Judge::from(&net), 0.0, seed),
            settings.clone(),
            seed,
        )
    };
    // A decision with a choice.
    let mut g = new_game(6);
    let mut random = RandomPlayer::new(6);
    let view = loop {
        let view = PlayerView::new(&g).unwrap();
        if view.actions().len() > 2 {
            break view;
        }
        let a = random.choose(&view);
        g.apply(&a).unwrap();
    };
    let a = search(1).analyse(&view);
    assert_eq!(
        a,
        search(1).analyse(&view),
        "the same seed gives the same analysis"
    );
    assert_eq!(a.len(), view.actions().len());
    // The first iteration judges the root; each later one visits one move.
    assert_eq!(a.iter().map(|x| x.1).sum::<u32>(), 11);
    // Whole games with legal actions.
    let mut g = new_game(7);
    let mut players: [Box<dyn Player>; 2] = [Box::new(search(7)), Box::new(RandomPlayer::new(7))];
    while let Some(view) = PlayerView::new(&g) {
        let a = players[view.player().index()].choose(&view);
        g.apply(&a).expect("the search picks a legal action");
    }
    assert!(g.result().is_some());
}

#[test]
fn devices_go_by_name_and_a_missing_gpu_is_an_error() {
    use ygo_ai::neural::device;
    assert_eq!(device("cpu").unwrap(), cpu());
    for name in ["", "gpu", "cudas", "cuda:", "cuda:x", "cuda:-1"] {
        let err = device(name).unwrap_err();
        assert!(err.contains("expected cpu, cuda"), "{name}: {err}");
    }
    // No machine has this many: an error, not burn's panic at first use.
    let err = device("cuda:999").unwrap_err();
    if cfg!(feature = "cuda") {
        assert!(err.contains("no NVIDIA GPU number 999"), "{err}");
    } else {
        assert!(err.contains("--features cuda"), "{err}");
        assert_eq!(device("cuda").unwrap_err(), err);
    }
}

#[test]
fn a_checkpoint_loads_at_its_own_widths() {
    use ygo_ai::neural::Widths;
    let device = cpu();
    let batch = decisions(13, 10);
    let x = Inputs::new(&batch, &device);
    for w in Widths::ALL {
        let net = Net::with_widths(&device, w);
        assert_eq!(net.widths(), w);
        let path = std::env::temp_dir().join(format!(
            "ygo-widths-{}-{}-{}.bpk",
            w.state,
            w.cards,
            std::process::id()
        ));
        net.save(&path).unwrap();
        let loaded = Net::load(&path, &device).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded.widths(), w, "the loader finds the file's widths");
        assert_eq!(floats(net.forward(&x).0), floats(loaded.forward(&x).0));
    }
    let shipped = ygo_engine::testing::root().join("data/networks/best.bpk");
    // Network v2 (2026-12-05): the shipped network has a card table.
    assert_eq!(
        Net::load(&shipped, &device).unwrap().widths(),
        Widths::CARDS
    );
    assert!(Net::from_bytes(b"not a network".to_vec(), &device).is_err());
}

// A network with a card table reads the rows: the same features with other
// rows give other outputs; a network without one ignores them.
#[test]
fn a_card_table_reads_the_card_rows() {
    use ygo_ai::neural::Widths;
    let device = cpu();
    let batch = decisions(15, 6);
    let mut moved = batch.clone();
    for e in &mut moved {
        for r in e.card_rows.iter_mut().chain(&mut e.action_rows) {
            if *r != 0 {
                *r = *r % 500 + 1;
            }
        }
    }
    let (x, y) = (Inputs::new(&batch, &device), Inputs::new(&moved, &device));
    let with = Net::with_widths(&device, Widths::CARDS);
    assert_ne!(floats(with.forward(&x).1), floats(with.forward(&y).1));
    let without = Net::with_widths(&device, Widths::WIDE);
    assert_eq!(floats(without.forward(&x).1), floats(without.forward(&y).1));
}

// The warm start of Network v2: a wide network (as the one shipped before
// it) with an added card table plays exactly as before, and training makes
// the table read rows.
#[test]
fn an_added_card_table_changes_nothing_until_trained() {
    use ygo_ai::neural::Widths;
    let device = cpu();
    let wide = std::env::temp_dir().join(format!("ygo-warm-{}.bpk", std::process::id()));
    Net::with_widths(&device, Widths::WIDE).save(&wide).unwrap();
    let net = Net::load(&wide, &device).unwrap();
    let batch = decisions(17, 10);
    let x = Inputs::new(&batch, &device);
    let warm = net.clone().with_card_table(&device, Widths::CARDS.cards);
    assert_eq!(warm.widths(), Widths::CARDS);
    let (a, b) = (net.forward(&x), warm.forward(&x));
    assert_eq!(floats(a.0), floats(b.0));
    assert_eq!(floats(a.1), floats(b.1.clone()));
    // A table already there stays.
    assert_eq!(
        floats(warm.clone().with_card_table(&device, 8).forward(&x).1),
        floats(b.1)
    );
    // A few training steps on a fixed target, then other rows give other
    // outputs.
    let device = cpu().autodiff();
    let mut warm = Net::load(&wide, &device)
        .unwrap()
        .with_card_table(&device, Widths::CARDS.cards);
    std::fs::remove_file(&wide).ok();
    let x = Inputs::new(&batch, &device);
    let n = batch.len();
    let wins = Tensor::<1>::ones([n], &device);
    let mut opt = AdamConfig::new().init();
    for _ in 0..5 {
        let loss = (warm.forward(&x).1 - wins.clone()).powf_scalar(2.0).mean();
        let grads = GradientsParams::from_grads(loss.backward(), &warm);
        warm = opt.step(1e-3, warm, grads);
    }
    let mut moved = batch.clone();
    for e in &mut moved {
        for r in &mut e.card_rows {
            if *r != 0 {
                *r = *r % 500 + 1;
            }
        }
    }
    let y = Inputs::new(&moved, &device);
    assert_ne!(floats(warm.forward(&x).1), floats(warm.forward(&y).1));
}

// Owner, 2026-12-27: a draw is punished, for both players, less than a loss.
#[test]
fn the_search_dislikes_a_draw() {
    let decks = [pool_list(0), pool_list(1)];
    let mut setup = GameSetup::new(decks, 3);
    setup.max_turns = 1; // Ending the first turn ends the game: a draw.
    let mut g = Game::new(shared_from(ygo_cards::registry()), &setup).unwrap();
    while !g.actions().contains(&Action::EndTurn) {
        let action = g.actions()[0].clone();
        g.apply(&action).unwrap();
    }
    let player = NeuralPlayer::new(Judge::from(&Net::new(&cpu())), 0.0, 1);
    let settings = MctsSettings {
        iterations: 300,
        ..Default::default()
    };
    let analysis = MctsPlayer::new(player, settings, 1).analyse(&PlayerView::new(&g).unwrap());
    let end = analysis.iter().find(|a| a.0 == Action::EndTurn).unwrap();
    assert!(end.1 > 0, "never tried");
    assert_eq!(end.2, f64::from(DRAW));
}
