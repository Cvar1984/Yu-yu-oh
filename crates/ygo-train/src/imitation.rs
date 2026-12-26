//! Imitation (M6 step 4): the network learns to choose what a teacher bot
//! chose and to foresee who won, from game records (`ygo sim --record`).
//!
//! Records are small (the actions), the numbers of a decision are not (about
//! 120 KB each), so each epoch replays the records, mixes the teacher's
//! decisions in their short form in a pool, and writes them out in full only
//! for their batch. All of it runs ahead on every core (`ahead`), so that
//! the training itself never waits for it.
//! Every `holdout`-th record is kept out of training to measure how often
//! the network agrees with the teacher on games it never saw.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::Scope;

use burn::optim::{AdamConfig, GradientsAccumulator, GradientsParams};
use burn::prelude::*;
use burn::tensor::activation::log_softmax;
use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use ygo_ai::encode::{Decision, Encoded, decision};
use ygo_ai::neural::{Net, Padded};
use ygo_ai::worth;
use ygo_engine::{GameRecord, PlayerView, RecordError, Shared};

/// One decision to learn from.
#[derive(Debug, Clone)]
pub struct Sample {
    pub decision: Decision,
    /// The teacher's action, as an index into the legal actions.
    pub action: usize,
    /// The target over the legal actions, summing to 1: all on `action`
    /// for a recorded choice, the search's visit shares when distilling.
    pub policy: Vec<f32>,
    /// What the game's result is worth to the decider (`ygo_ai::worth`).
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
            let value = record.result.map_or(0.0, |r| worth(r, decider));
            let mut policy = vec![0.0; view.actions().len()];
            policy[action] = 1.0;
            out.push(Sample {
                decision: decision(&view),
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
    /// With more than one device each batch is shared out among them, which
    /// changes the speed and not what is learned; all else runs on the first.
    pub devices: Vec<Device>,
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
            devices: vec![ygo_ai::neural::cpu()],
        }
    }
}

/// Scored decks to learn building from, mixed among the games.
pub struct Picks<'a> {
    pub decks: usize,
    /// The samples of deck `i`; the seed differs each epoch, so other parts
    /// of the deck are seen (`building::samples`).
    #[allow(clippy::type_complexity)]
    pub samples_of: &'a (dyn Fn(usize, u64) -> Vec<Sample> + Sync),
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

/// `work` done on each of `items` by every core, ahead of the reader but
/// only a few results; they come in the order of the items.
fn ahead<'s, T: 's, R: Send + 's>(
    scope: &'s Scope<'s, '_>,
    items: impl Iterator<Item = T> + Send + 's,
    work: impl Fn(T) -> R + Send + Sync + 's,
) -> impl Iterator<Item = R> + Send + 's {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let (queue, results) = sync_channel::<Receiver<R>>(threads);
    let source = Arc::new((Mutex::new((items.fuse(), queue)), work));
    for _ in 0..threads {
        let source = source.clone();
        scope.spawn(move || {
            loop {
                let (done, result) = sync_channel(1);
                // The place in the queue is taken together with the item.
                let item = {
                    let mut next = source.0.lock().expect("no other worker panicked");
                    let Some(item) = next.0.next() else { return };
                    if next.1.send(result).is_err() {
                        return; // The reader stopped early.
                    }
                    item
                };
                let _ = done.send((source.1)(item));
            }
        });
    }
    let results = results.into_iter();
    results.map(|r| r.recv().expect("no worker panicked"))
}

/// A batch, or one device's part of it, in main memory, ready for the
/// network.
struct Batch {
    size: usize,
    x: Padded,
    policy: TensorData,
    value: TensorData,
}

impl Batch {
    fn new(samples: &[Sample], shared: &Shared) -> Self {
        let full: Vec<Encoded> = samples.iter().map(|s| s.decision.full(shared)).collect();
        let x = Padded::new(&full);
        let (size, width) = (samples.len(), x.actions());
        let mut policy = vec![0.0f32; size * width];
        for (row, s) in policy.chunks_mut(width).zip(samples) {
            row[..s.policy.len()].copy_from_slice(&s.policy);
        }
        let value: Vec<f32> = samples.iter().map(|s| s.value).collect();
        Self {
            size,
            x,
            policy: TensorData::new(policy, vec![size, width]),
            value: TensorData::new(value, vec![size]),
        }
    }
}

/// Samples waiting to be mixed and batched.
struct Mixer {
    waiting: Vec<Sample>,
    /// Batches are cut when this many wait, down to half of it.
    room: usize,
    batch: usize,
}

impl Mixer {
    /// Mixes the waiting samples and cuts batches; with `all`, until none
    /// is left.
    fn cut(&mut self, all: bool, rng: &mut ChaCha8Rng) -> Vec<Vec<Sample>> {
        let mut out = Vec::new();
        for i in (1..self.waiting.len()).rev() {
            self.waiting
                .swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        while self.waiting.len() >= self.batch || (all && !self.waiting.is_empty()) {
            let left = self.waiting.len().saturating_sub(self.batch);
            out.push(self.waiting.split_off(left));
            if !all && left < self.room / 2 {
                break;
            }
        }
        out
    }
}

/// Held-out agreement and value error of `net` on `samples`.
fn evaluate(
    net: &Net,
    samples: &[Sample],
    shared: &Shared,
    batch: usize,
    device: &Device,
) -> (f32, f32) {
    let (mut agree, mut error) = (0usize, 0.0f32);
    std::thread::scope(|scope| {
        let batches = ahead(scope, samples.chunks(batch), |chunk| {
            (chunk, Batch::new(chunk, shared))
        });
        for (chunk, b) in batches {
            let (logits, values) = net.forward(&b.x.on(device));
            let width = logits.dims()[1];
            let logits: Vec<f32> = logits.into_data().try_to_vec::<f32>().expect("f32");
            let values: Vec<f32> = values.into_data().try_to_vec::<f32>().expect("f32");
            for (i, s) in chunk.iter().enumerate() {
                let row = &logits[i * width..i * width + s.decision.action_count()];
                let best = (0..row.len())
                    .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                    .unwrap_or(0);
                agree += usize::from(best == s.action);
                error += (values[i] - s.value).powi(2);
            }
        }
    });
    let n = samples.len().max(1) as f32;
    (agree as f32 / n, error / n)
}

/// Trains `net` on the teacher decisions of `records`, calling `report`
/// before training (epoch 0) and after each epoch. Returns the trained network, ready to play.
pub fn train(
    net: Net,
    records: &[GameRecord],
    shared: &Shared,
    teacher: &(dyn Fn(&str) -> bool + Sync),
    opts: &Options,
    report: &mut dyn FnMut(&Epoch),
) -> Result<Net, RecordError> {
    train_on(
        net,
        records.len(),
        &|i| samples(&records[i], shared, teacher),
        None,
        shared,
        opts,
        report,
    )
}

/// Trains `net` on the samples of `games` games, `samples_of(i)` giving
/// game `i`'s (encoded again each epoch, so memory holds only the games),
/// and on the `picks` of scored decks, in batches of their own. Only games
/// are held out. `shared` is the card pool of them all.
/// The policy loss is the cross-entropy against each sample's target.
/// The training runs on `opts.devices`; the network returned is back on
/// the device `net` was on, ready to play or save.
pub fn train_on(
    mut net: Net,
    games: usize,
    samples_of: &(dyn Fn(usize) -> Result<Vec<Sample>, RecordError> + Sync),
    picks: Option<&Picks>,
    shared: &Shared,
    opts: &Options,
    report: &mut dyn FnMut(&Epoch),
) -> Result<Net, RecordError> {
    let home = net
        .devices()
        .into_iter()
        .next()
        .unwrap_or_else(ygo_ai::neural::cpu);
    let plain = opts.devices[0].clone();
    let devices: Vec<Device> = opts.devices.iter().map(|d| d.clone().autodiff()).collect();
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
    let (agreement, value_error) = evaluate(&net, &held_out, shared, opts.batch, &plain);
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
    let mut trained = net.fork(&devices[0]).train();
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
        let mut rng = ChaCha8Rng::seed_from_u64(rng.next_u64());
        let order: Vec<(usize, u64)> = order.into_iter().map(|i| (i, rng.next_u64())).collect();
        let mut seen = 0usize;
        // Summed loss, and batches, of the games and of the picks.
        let mut losses = [0.0f32; 2];
        let mut batches_of = [0usize; 2];
        std::thread::scope(|scope| -> Result<(), RecordError> {
            let mut samples = ahead(scope, order.into_iter(), |(i, seed)| {
                match (training.get(i), picks) {
                    (Some(&game), _) => samples_of(game).map(|s| (false, s)),
                    (None, Some(p)) => Ok((true, (p.samples_of)(i - training.len(), seed))),
                    (None, None) => unreachable!("no deck without picks"),
                }
            });
            let mixer = |room, batch| Mixer {
                waiting: Vec::new(),
                room,
                batch,
            };
            let mut mixers = [
                mixer(opts.pool, opts.batch),
                mixer(4 * opts.pick_batch, opts.pick_batch),
            ];
            let mut ready = VecDeque::new();
            let mut over = false;
            let mixed = std::iter::from_fn(move || {
                loop {
                    if let Some(batch) = ready.pop_front() {
                        return Some(batch);
                    }
                    if over {
                        return None;
                    }
                    match samples.next() {
                        Some(Ok((picks, new))) => {
                            let m = &mut mixers[usize::from(picks)];
                            m.waiting.extend(new);
                            if m.waiting.len() >= m.room {
                                let cut = m.cut(false, &mut rng).into_iter();
                                ready.extend(cut.map(|b| Ok((picks, b))));
                            }
                        }
                        Some(Err(e)) => ready.push_back(Err(e)),
                        None => {
                            over = true;
                            for (m, picks) in mixers.iter_mut().zip([false, true]) {
                                let cut = m.cut(true, &mut rng).into_iter();
                                ready.extend(cut.map(|b| Ok((picks, b))));
                            }
                        }
                    }
                }
            });
            let batches = ahead(scope, mixed, |next: Result<_, RecordError>| {
                next.map(|(picks, samples): (bool, Vec<Sample>)| {
                    let share = samples.len().div_ceil(opts.devices.len());
                    let parts = samples.chunks(share).map(|part| Batch::new(part, shared));
                    (picks, samples.len(), parts.collect::<Vec<_>>())
                })
            });
            // Losses still on the device: reading one waits for the device,
            // so they are read a few at a time.
            let mut unread: Vec<(usize, Tensor<1>)> = Vec::new();
            let mut read = |unread: &mut Vec<(usize, Tensor<1>)>| {
                for (kind, loss) in unread.drain(..) {
                    losses[kind] += loss.into_scalar::<f32>();
                }
            };
            for batch in batches {
                let (picks, size, parts) = batch?;
                seen += size;
                batches_of[usize::from(picks)] += 1;
                // Every device gets its work before any answer is awaited.
                let mut grads = Vec::new();
                for (part, device) in parts.into_iter().zip(&devices) {
                    let net = match grads.is_empty() {
                        true => trained.clone(),
                        false => trained.clone().fork(device),
                    };
                    let target = Tensor::<2>::from_data(part.policy, device);
                    let value = Tensor::<1>::from_data(part.value, device);
                    let (logits, v) = net.forward(&part.x.on(device));
                    let cross_entropy = -(log_softmax(logits, 1) * target).sum_dim(1).mean();
                    let loss = cross_entropy + (v - value).powf_scalar(2.0).mean();
                    // Its share of the whole batch's mean.
                    let loss = loss * (part.size as f32 / size as f32);
                    unread.push((usize::from(picks), loss.clone().inner()));
                    grads.push(GradientsParams::from_grads(loss.backward(), &net));
                }
                let mut sum = GradientsAccumulator::new();
                for g in grads {
                    sum.accumulate(&trained, g.to_device(&plain, &trained));
                }
                trained = optimizer.step(opts.learning_rate, trained.clone(), sum.grads());
                if unread.len() >= 8 {
                    read(&mut unread);
                }
            }
            read(&mut unread);
            Ok(())
        })?;
        let [loss, pick_loss] = [0, 1].map(|kind| losses[kind] / batches_of[kind] as f32);
        let playing = trained.valid().to_device(&plain);
        let (agreement, value_error) = evaluate(&playing, &held_out, shared, opts.batch, &plain);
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

#[cfg(test)]
mod tests {
    use super::ahead;

    #[test]
    fn work_done_ahead_comes_in_order_and_stops_with_its_reader() {
        std::thread::scope(|scope| {
            let doubled: Vec<u64> = ahead(scope, 0..500u64, |i| {
                // Later items finish first.
                std::thread::sleep(std::time::Duration::from_micros(500 - i));
                2 * i
            })
            .collect();
            assert!(doubled.iter().copied().eq((0..500).map(|i| 2 * i)));
            // A reader that stops early (a broken record) holds nobody up.
            assert_eq!(ahead(scope, 0.., |i: u64| i).nth(3), Some(3));
        });
    }
}
