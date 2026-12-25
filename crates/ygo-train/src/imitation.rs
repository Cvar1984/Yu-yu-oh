//! Imitation (M6 step 4): the network learns to choose what a teacher bot
//! chose and to foresee who won, from game records (`ygo sim --record`).
//!
//! Records are small (the actions), encoded decisions are not (about
//! 80 KB each), so each epoch replays the records and encodes the
//! teacher's decisions as it goes, mixing them in a pool before batching.
//! Every `holdout`-th record is kept out of training to measure how often
//! the network agrees with the teacher on games it never saw.

use burn::optim::{AdamConfig, GradientsParams};
use burn::prelude::*;
use burn::tensor::activation::log_softmax;
use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use ygo_ai::encode::{Encoded, encode};
use ygo_ai::neural::{Inputs, Net};
use ygo_engine::{GameRecord, GameResult, PlayerView, RecordError, Shared};

/// One decision to learn from.
#[derive(Debug, Clone)]
pub struct Sample {
    pub encoded: Encoded,
    /// The teacher's action, as an index into the legal actions.
    pub action: usize,
    /// The target over the legal actions, summing to 1: all on `action`
    /// for a recorded choice, the search's visit shares when distilling.
    pub policy: Vec<f32>,
    /// The game's result for the decider: 1 won, -1 lost, 0 drawn.
    pub value: f32,
}

/// The decisions of `record` made by a player whose label `teacher`
/// accepts, with more than one legal action.
pub fn samples(
    record: &GameRecord,
    shared: &Shared,
    teacher: &dyn Fn(&str) -> bool,
) -> Result<Vec<Sample>, RecordError> {
    let mut game = record.start(shared)?;
    let mut out = Vec::new();
    for (index, a) in record.actions.iter().enumerate() {
        let view = PlayerView::new(&game).expect("a recorded action has a decision");
        let decider = view.player();
        if view.actions().len() > 1 && teacher(&record.header.players[decider.index()]) {
            let action = view
                .actions()
                .iter()
                .position(|x| *x == a.action)
                .expect("a recorded action is legal");
            let value = match record.result {
                Some(GameResult::Win { winner, .. }) if winner == decider => 1.0,
                Some(GameResult::Win { .. }) => -1.0,
                _ => 0.0,
            };
            let mut policy = vec![0.0; view.actions().len()];
            policy[action] = 1.0;
            out.push(Sample {
                encoded: encode(&view),
                action,
                policy,
                value,
            });
        }
        GameRecord::step(&mut game, index, a)?;
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct Options {
    pub epochs: usize,
    pub batch: usize,
    pub learning_rate: f64,
    /// Every this many records, one is held out for evaluation.
    pub holdout: usize,
    /// Samples mixed before batching.
    pub pool: usize,
    /// Deck picks per batch (`Picks`): each holds every card that may come
    /// next, so they are far larger than a game's decisions and never share
    /// a batch with them.
    pub pick_batch: usize,
    pub seed: u64,
    /// Where the network trains and is evaluated (`ygo_ai::neural::device`);
    /// it comes back on the device it was on.
    pub device: Device,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            epochs: 3,
            batch: 128,
            learning_rate: 1e-3,
            holdout: 10,
            pool: 2048,
            pick_batch: 16,
            seed: 1,
            device: ygo_ai::neural::cpu(),
        }
    }
}

/// Scored decks to learn building from, mixed among the games.
pub struct Picks<'a> {
    pub decks: usize,
    /// The samples of deck `i`; the seed differs each epoch, so other parts
    /// of the deck are seen (`building::samples`).
    #[allow(clippy::type_complexity)]
    pub samples_of: &'a dyn Fn(usize, u64) -> Vec<Sample>,
}

/// What one epoch did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Epoch {
    pub epoch: usize,
    pub samples: usize,
    /// Mean training loss (policy cross-entropy plus value error).
    pub loss: f32,
    /// The same over the deck picks; not a number without any.
    pub pick_loss: f32,
    /// Held-out decisions where the network's most likely action is the
    /// teacher's.
    pub agreement: f32,
    /// Mean squared value error on held-out decisions.
    pub value_error: f32,
    pub held_out: usize,
    pub seconds: f64,
}

/// Held-out agreement and value error of `net` on `samples`.
fn evaluate(net: &Net, samples: &[Sample], batch: usize, device: &Device) -> (f32, f32) {
    let (mut agree, mut error) = (0usize, 0.0f32);
    for chunk in samples.chunks(batch) {
        let encoded: Vec<Encoded> = chunk.iter().map(|s| s.encoded.clone()).collect();
        let (logits, values) = net.forward(&Inputs::new(&encoded, device));
        let width = logits.dims()[1];
        let logits: Vec<f32> = logits.into_data().try_to_vec::<f32>().expect("f32");
        let values: Vec<f32> = values.into_data().try_to_vec::<f32>().expect("f32");
        for (i, s) in chunk.iter().enumerate() {
            let row = &logits[i * width..i * width + s.encoded.action_count()];
            let best = (0..row.len())
                .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                .unwrap_or(0);
            agree += usize::from(best == s.action);
            error += (values[i] - s.value).powi(2);
        }
    }
    let n = samples.len().max(1) as f32;
    (agree as f32 / n, error / n)
}

/// Trains `net` on the teacher decisions of `records`, calling `report`
/// before training (epoch 0) and after each epoch. Returns the trained network, ready to play.
pub fn train(
    net: Net,
    records: &[GameRecord],
    shared: &Shared,
    teacher: &dyn Fn(&str) -> bool,
    opts: &Options,
    report: &mut dyn FnMut(&Epoch),
) -> Result<Net, RecordError> {
    train_on(
        net,
        records.len(),
        &|i| samples(&records[i], shared, teacher),
        None,
        opts,
        report,
    )
}

/// Trains `net` on the samples of `games` games, `samples_of(i)` giving
/// game `i`'s (encoded again each epoch, so memory holds only the games),
/// and on the `picks` of scored decks, in batches of their own. Only games
/// are held out.
/// The policy loss is the cross-entropy against each sample's target.
/// The training runs on `opts.device`; the network returned is back on
/// the device `net` was on, ready to play or save.
pub fn train_on(
    mut net: Net,
    games: usize,
    samples_of: &dyn Fn(usize) -> Result<Vec<Sample>, RecordError>,
    picks: Option<&Picks>,
    opts: &Options,
    report: &mut dyn FnMut(&Epoch),
) -> Result<Net, RecordError> {
    let home = net
        .devices()
        .into_iter()
        .next()
        .unwrap_or_else(ygo_ai::neural::cpu);
    let plain = opts.device.clone();
    let device = plain.clone().autodiff();
    net = net.to_device(&plain);
    let mut held_out = Vec::new();
    let mut training = Vec::new();
    for i in 0..games {
        if opts.holdout > 0 && i % opts.holdout == opts.holdout - 1 {
            held_out.extend(samples_of(i)?);
        } else {
            training.push(i);
        }
    }
    // Epoch 0: the network before training, as a baseline.
    let (agreement, value_error) = evaluate(&net, &held_out, opts.batch, &plain);
    report(&Epoch {
        epoch: 0,
        samples: 0,
        loss: f32::NAN,
        pick_loss: f32::NAN,
        agreement,
        value_error,
        held_out: held_out.len(),
        seconds: 0.0,
    });
    let mut trained = net.fork(&device).train();
    let mut optimizer = AdamConfig::new().init();
    let mut rng = ChaCha8Rng::seed_from_u64(opts.seed);
    for epoch in 1..=opts.epochs {
        let started = std::time::Instant::now();
        // Records, then decks, in a new order each epoch.
        let decks = picks.map_or(0, |p| p.decks);
        let mut order: Vec<usize> = (0..training.len() + decks).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        let mut seen = 0usize;
        // Summed loss and batches, of the games and of the picks.
        let mut losses = [(0.0f32, 0usize); 2];
        let mut pool: Vec<Sample> = Vec::with_capacity(opts.pool + 512);
        let mut pick_pool: Vec<Sample> = Vec::new();
        // (what the pool holds, its size, the batch)
        let game_sizes = (0, opts.pool, opts.batch);
        let pick_sizes = (1, 4 * opts.pick_batch, opts.pick_batch);
        let mut step = |batch: Vec<Sample>, trained: Net| -> (Net, f32) {
            let encoded: Vec<Encoded> = batch.iter().map(|s| s.encoded.clone()).collect();
            let x = Inputs::new(&encoded, &device);
            let n = batch.len();
            let width = x.action_mask.dims()[1];
            let mut policy = vec![0.0f32; n * width];
            for (i, s) in batch.iter().enumerate() {
                policy[i * width..i * width + s.policy.len()].copy_from_slice(&s.policy);
            }
            let target = Tensor::<2>::from_data(TensorData::new(policy, vec![n, width]), &device);
            let value = Tensor::<1>::from_data(
                TensorData::new(batch.iter().map(|s| s.value).collect::<Vec<_>>(), vec![n]),
                &device,
            );
            let (logits, v) = trained.forward(&x);
            let cross_entropy = -(log_softmax(logits, 1) * target).sum_dim(1).mean();
            let loss = cross_entropy + (v - value).powf_scalar(2.0).mean();
            let l = loss.clone().into_scalar::<f32>();
            let grads = GradientsParams::from_grads(loss.backward(), &trained);
            (optimizer.step(opts.learning_rate, trained, grads), l)
        };
        let mut drain = |pool: &mut Vec<Sample>,
                         (kind, size, batch_size): (usize, usize, usize),
                         all: bool,
                         trained: &mut Net,
                         rng: &mut ChaCha8Rng| {
            for i in (1..pool.len()).rev() {
                pool.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
            }
            while pool.len() >= batch_size || (all && !pool.is_empty()) {
                let take = pool.len().min(batch_size);
                let batch: Vec<Sample> = pool.drain(pool.len() - take..).collect();
                seen += batch.len();
                let (next, l) = step(batch, trained.clone());
                *trained = next;
                losses[kind].0 += l;
                losses[kind].1 += 1;
                if !all && pool.len() < size / 2 {
                    break;
                }
            }
        };
        for &i in &order {
            if let Some(&game) = training.get(i) {
                pool.extend(samples_of(game)?);
                if pool.len() >= opts.pool {
                    drain(&mut pool, game_sizes, false, &mut trained, &mut rng);
                }
            } else if let Some(picks) = picks {
                pick_pool.extend((picks.samples_of)(i - training.len(), rng.next_u64()));
                if pick_pool.len() >= pick_sizes.1 {
                    drain(&mut pick_pool, pick_sizes, false, &mut trained, &mut rng);
                }
            }
        }
        drain(&mut pool, game_sizes, true, &mut trained, &mut rng);
        drain(&mut pick_pool, pick_sizes, true, &mut trained, &mut rng);
        let [loss, pick_loss] = losses.map(|(sum, n)| sum / n as f32);
        let playing = trained.valid().to_device(&plain);
        let (agreement, value_error) = evaluate(&playing, &held_out, opts.batch, &plain);
        report(&Epoch {
            epoch,
            samples: seen,
            loss,
            pick_loss,
            agreement,
            value_error,
            held_out: held_out.len(),
            seconds: started.elapsed().as_secs_f64(),
        });
    }
    Ok(trained.valid().to_device(&home))
}
