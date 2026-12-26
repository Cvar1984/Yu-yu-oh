//! The neural policy and value (M6 step 3, `docs/m6-plan.md`), with burn.
//!
//! The network reads `encode::Encoded`:
//! - each card vector goes through a per-card net; the results are
//!   averaged in two groups, the cards in play (hands, field, Graveyards,
//!   banished, Extra Decks, choices, chain) and the viewer's own Deck, so
//!   the Deck's thirty-odd cards do not drown the board;
//! - each lingering effect goes through its own small net, averaged;
//! - the averages and the game vector make a 256-number state;
//! - each legal action is scored against the state (one logit each, so
//!   any number of legal actions works), and the value head gives the
//!   expected result for the decider, -1 to 1.
//!
//! Averages, not sums: a sum over many cards saturated the value head in
//! the library trial.
//!
//! A network with a card table (`Widths::cards` above 0, Network v2,
//! `docs/network-v2-plan.md`) also learns a vector per card: the table row
//! of each card (`Encoded::card_rows`) is projected and added to the first
//! card layer, and the rows of an action's card, first target and first
//! cost (`Encoded::action_rows`) to the action layer.

use std::path::Path;

use burn::nn::{Embedding, EmbeddingConfig, Initializer, Linear, LinearConfig};
use burn::prelude::*;
pub use burn::tensor::Device;
use burn::tensor::activation::relu;
use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use ygo_engine::{Action, PlayerView};

use crate::Player;
use crate::encode::{
    ACTION_CARDS, ACTION_F, ACTION_ROWS, CARD_F, CARD_ROWS, DECK_FLAG, Encoded, GLOBAL_F,
    LINGER_CARDS, LINGER_F, TEXT_F, TEXT_START, decision,
};
pub use crate::judge::Judge;

/// The sizes of the network's hidden layers. A checkpoint does not record
/// them: `Net::load` tries each of `Widths::ALL` until one fits the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Widths {
    pub card: usize,
    pub linger: usize,
    pub state: usize,
    pub action: usize,
    /// Numbers per card in the card table; 0 for no table.
    pub cards: usize,
}

impl Widths {
    /// The network of M6 steps 3 to 5 (`owner-2`, the first self-play run).
    pub const BASE: Widths = Widths {
        card: 128,
        linger: 64,
        state: 256,
        action: 128,
        cards: 0,
    };
    /// Twice as wide (owner, 2026-11-25: self-play stalled at the base size).
    pub const WIDE: Widths = Widths {
        card: 256,
        linger: 128,
        state: 512,
        action: 256,
        cards: 0,
    };
    /// The wide network with a card table (Network v2, owner 2026-12-05).
    pub const CARDS: Widths = Widths {
        cards: 32,
        ..Widths::WIDE
    };
    pub const ALL: [Widths; 3] = [Widths::BASE, Widths::WIDE, Widths::CARDS];
}

#[derive(Module, Debug)]
pub struct Net {
    pub(crate) card1: Linear,
    pub(crate) card2: Linear,
    pub(crate) linger1: Linear,
    pub(crate) linger2: Linear,
    pub(crate) state1: Linear,
    pub(crate) state2: Linear,
    pub(crate) act: Linear,
    pub(crate) act_state: Linear,
    pub(crate) act_out: Linear,
    pub(crate) value: Linear,
    pub(crate) cards: Option<CardTable>,
}

/// A learned vector per card row, and its projections into the first card
/// layer and the action layer.
#[derive(Module, Debug)]
pub struct CardTable {
    pub(crate) rows: Embedding,
    pub(crate) card: Linear,
    pub(crate) action: Linear,
}

impl CardTable {
    /// A table for widths `w`; with `silent`, the projections start at
    /// zero, so the table changes nothing until it is trained.
    fn new(device: &Device, w: Widths, silent: bool) -> Self {
        let l = |i, o| {
            let config = LinearConfig::new(i, o);
            if silent {
                config.with_initializer(Initializer::Zeros).init(device)
            } else {
                config.init(device)
            }
        };
        Self {
            // Small vectors at first, so the features lead early on.
            rows: EmbeddingConfig::new(CARD_ROWS, w.cards)
                .with_initializer(Initializer::Normal {
                    mean: 0.0,
                    std: 0.1,
                })
                .init(device),
            card: l(w.cards, w.card),
            action: l(ACTION_ROWS * w.cards, w.action),
        }
    }
}

/// A batch of decisions as tensors, padded to the largest one; masks mark
/// what is real.
#[derive(Debug, Clone)]
pub struct Inputs {
    /// [B, cards, CARD_F]
    pub cards: Tensor<3>,
    /// [B, cards]: 1 for a card in play.
    pub table_mask: Tensor<2>,
    /// [B, cards]: 1 for a card of the viewer's own Deck.
    pub deck_mask: Tensor<2>,
    /// [B, lingering, LINGER_F]
    pub lingering: Tensor<3>,
    /// [B, lingering]
    pub linger_mask: Tensor<2>,
    /// [B, GLOBAL_F]
    pub globals: Tensor<2>,
    /// [B, actions, ACTION_F]
    pub actions: Tensor<3>,
    /// [B, actions]
    pub action_mask: Tensor<2>,
    /// [B, cards]: each card's table row (0 for padding).
    pub card_rows: Tensor<2, Int>,
    /// [B, actions * ACTION_ROWS]
    pub action_rows: Tensor<2, Int>,
}

/// `Inputs` still in main memory: any thread can prepare them while another
/// keeps the GPU busy.
pub struct Padded {
    cards: TensorData,
    table_mask: TensorData,
    deck_mask: TensorData,
    lingering: TensorData,
    linger_mask: TensorData,
    globals: TensorData,
    actions: TensorData,
    action_mask: TensorData,
    card_rows: TensorData,
    action_rows: TensorData,
}

impl Inputs {
    /// Pads and stacks `batch` on `device`.
    pub fn new(batch: &[Encoded], device: &Device) -> Self {
        Padded::new(batch).on(device)
    }
}

impl Padded {
    /// Pads and stacks `batch`.
    pub fn new(batch: &[Encoded]) -> Self {
        let b = batch.len();
        // At least one row everywhere, so no tensor has a zero dimension.
        let n = batch
            .iter()
            .map(Encoded::card_count)
            .max()
            .unwrap_or(0)
            .max(1);
        let l = batch
            .iter()
            .map(Encoded::lingering_count)
            .max()
            .unwrap_or(0)
            .max(1);
        let a = batch
            .iter()
            .map(Encoded::action_count)
            .max()
            .unwrap_or(0)
            .max(1);
        let mut cards = vec![0.0; b * n * CARD_F];
        let mut table = vec![0.0; b * n];
        let mut deck = vec![0.0; b * n];
        let mut lingering = vec![0.0; b * l * LINGER_F];
        let mut lmask = vec![0.0; b * l];
        let mut globals = vec![0.0; b * GLOBAL_F];
        let mut actions = vec![0.0; b * a * ACTION_F];
        let mut amask = vec![0.0; b * a];
        let mut card_rows = vec![0i64; b * n];
        let mut action_rows = vec![0i64; b * a * ACTION_ROWS];
        for (i, e) in batch.iter().enumerate() {
            for (j, &r) in e.card_rows.iter().enumerate() {
                card_rows[i * n + j] = i64::from(r);
            }
            for (j, &r) in e.action_rows.iter().enumerate() {
                action_rows[i * a * ACTION_ROWS + j] = i64::from(r);
            }
            for (j, v) in e.cards.chunks(CARD_F).enumerate() {
                cards[(i * n + j) * CARD_F..(i * n + j + 1) * CARD_F].copy_from_slice(v);
                if v[DECK_FLAG] == 1.0 {
                    deck[i * n + j] = 1.0;
                } else {
                    table[i * n + j] = 1.0;
                }
            }
            for (j, v) in e.lingering.chunks(LINGER_F).enumerate() {
                lingering[(i * l + j) * LINGER_F..(i * l + j + 1) * LINGER_F].copy_from_slice(v);
                lmask[i * l + j] = 1.0;
            }
            globals[i * GLOBAL_F..(i + 1) * GLOBAL_F].copy_from_slice(&e.globals);
            for (j, v) in e.actions.chunks(ACTION_F).enumerate() {
                actions[(i * a + j) * ACTION_F..(i * a + j + 1) * ACTION_F].copy_from_slice(v);
                amask[i * a + j] = 1.0;
            }
        }
        let t2 = |v: Vec<f32>, d: usize| TensorData::new(v, vec![b, d]);
        let t3 = |v: Vec<f32>, d: usize, f: usize| TensorData::new(v, vec![b, d, f]);
        let rows = |v: Vec<i64>, d: usize| TensorData::new(v, vec![b, d]);
        Self {
            card_rows: rows(card_rows, n),
            action_rows: rows(action_rows, a * ACTION_ROWS),
            cards: t3(cards, n, CARD_F),
            table_mask: t2(table, n),
            deck_mask: t2(deck, n),
            lingering: t3(lingering, l, LINGER_F),
            linger_mask: t2(lmask, l),
            globals: t2(globals, GLOBAL_F),
            actions: t3(actions, a, ACTION_F),
            action_mask: t2(amask, a),
        }
    }

    /// The most actions of one decision in the batch.
    pub fn actions(&self) -> usize {
        self.action_mask.shape()[1]
    }

    pub fn on(self, device: &Device) -> Inputs {
        Inputs {
            cards: Tensor::from_data(self.cards, device),
            table_mask: Tensor::from_data(self.table_mask, device),
            deck_mask: Tensor::from_data(self.deck_mask, device),
            lingering: Tensor::from_data(self.lingering, device),
            linger_mask: Tensor::from_data(self.linger_mask, device),
            globals: Tensor::from_data(self.globals, device),
            actions: Tensor::from_data(self.actions, device),
            action_mask: Tensor::from_data(self.action_mask, device),
            card_rows: Tensor::from_data(self.card_rows, device),
            action_rows: Tensor::from_data(self.action_rows, device),
        }
    }
}

/// The mean of `x` [B, N, H] over the rows `mask` [B, N] marks; zeros
/// where none is marked.
fn masked_mean(x: Tensor<3>, mask: Tensor<2>) -> Tensor<2> {
    let count = mask.clone().sum_dim(1).clamp_min(1.0);
    let sum: Tensor<2> = (x * mask.unsqueeze_dim(2)).sum_dim(1).squeeze_dim(1);
    sum / count
}

/// `layer` with `TEXT_F` more inputs, at weight zero, in each of the
/// `cards` card vectors its input ends with.
fn with_text_inputs(mut layer: Linear, cards: usize) -> Linear {
    layer.weight = layer.weight.map(|w| {
        let [inputs, outputs] = w.dims();
        let old_f = CARD_F - TEXT_F;
        let none = Tensor::zeros([TEXT_F, outputs], &w.device());
        let mut rows = Vec::new();
        let mut from = 0;
        for card in 0..cards {
            let text = inputs - (cards - card) * old_f + TEXT_START;
            rows.push(w.clone().slice([from..text, 0..outputs]));
            rows.push(none.clone());
            from = text;
        }
        rows.push(w.slice([from..inputs, 0..outputs]));
        Tensor::cat(rows, 0)
    });
    layer
}

impl Net {
    /// A new network of the base widths with random weights on `device`.
    pub fn new(device: &Device) -> Self {
        Self::with_widths(device, Widths::BASE)
    }

    /// A new network of widths `w` with random weights on `device`.
    pub fn with_widths(device: &Device, w: Widths) -> Self {
        Self::for_card_vectors(device, w, CARD_F)
    }

    /// A network whose card vectors are `card_f` numbers long: `CARD_F`, or
    /// less for a file saved before the card text was read.
    fn for_card_vectors(device: &Device, w: Widths, card_f: usize) -> Self {
        let l = |i, o| LinearConfig::new(i, o).init(device);
        Self {
            card1: l(card_f, w.card),
            card2: l(w.card, w.card),
            linger1: l(LINGER_F - LINGER_CARDS * (CARD_F - card_f), w.linger),
            linger2: l(w.linger, w.linger),
            state1: l(2 * w.card + w.linger + GLOBAL_F, w.state),
            state2: l(w.state, w.state),
            act: l(ACTION_F - ACTION_CARDS * (CARD_F - card_f), w.action),
            act_state: l(w.state, w.action),
            act_out: l(w.action, 1),
            value: l(w.state, 1),
            cards: (w.cards > 0).then(|| CardTable::new(device, w, false)),
        }
    }

    /// This network, made for card vectors without the `TEXT_F` numbers,
    /// taking them in with weight zero: it plays as it did, and training
    /// can start to use them.
    fn with_card_text(mut self) -> Self {
        self.card1 = with_text_inputs(self.card1, 1);
        self.linger1 = with_text_inputs(self.linger1, LINGER_CARDS);
        self.act = with_text_inputs(self.act, ACTION_CARDS);
        self
    }

    /// This network with a card table of `cards` numbers per card whose
    /// projections start at zero, so it plays exactly as before until
    /// training moves them (the warm start of Network v2, owner
    /// 2026-12-05). A network that has a table is returned unchanged.
    pub fn with_card_table(mut self, device: &Device, cards: usize) -> Self {
        if self.cards.is_none() {
            let w = Widths {
                cards,
                ..self.widths()
            };
            self.cards = Some(CardTable::new(device, w, true));
        }
        self
    }

    /// This network with its card table moved to a changed card pool: new
    /// row `r` takes old row `from[r]`, or zeros for a card the old pool
    /// lacked (no learned identity yet); rows past `from` keep their values.
    /// Every other weight is unchanged, so each old card plays as before. A
    /// network without a card table is returned unchanged.
    pub fn remap_card_rows(mut self, from: &[Option<usize>]) -> Self {
        if let Some(t) = self.cards.as_mut() {
            let weight = t.rows.weight.clone();
            t.rows.weight = weight.map(|w| {
                let [rows, dim] = w.dims();
                let device = w.device();
                let old: Vec<f32> = w.into_data().try_to_vec::<f32>().expect("f32 card rows");
                let mut new = old.clone();
                for (r, source) in from.iter().enumerate().take(rows) {
                    let row = &mut new[r * dim..(r + 1) * dim];
                    match source {
                        Some(o) => row.copy_from_slice(&old[o * dim..(o + 1) * dim]),
                        None => row.fill(0.0),
                    }
                }
                Tensor::from_data(TensorData::new(new, vec![rows, dim]), &device)
            });
        }
        self
    }

    /// The widths of this network's hidden layers.
    pub fn widths(&self) -> Widths {
        let [_, card] = self.card1.weight.dims();
        let [_, linger] = self.linger1.weight.dims();
        let [_, state] = self.state1.weight.dims();
        let [_, action] = self.act.weight.dims();
        let cards = self.cards.as_ref().map_or(0, |t| t.rows.weight.dims()[1]);
        Widths {
            card,
            linger,
            state,
            action,
            cards,
        }
    }

    /// Action logits [B, actions] (padding far below any real one) and
    /// values [B] in -1..1.
    pub fn forward(&self, x: &Inputs) -> (Tensor<2>, Tensor<1>) {
        let mut c = self.card1.forward(x.cards.clone());
        let mut a = self.act.forward(x.actions.clone());
        if let Some(t) = &self.cards {
            c = c + t.card.forward(t.rows.forward(x.card_rows.clone()));
            let [b, n, _] = a.dims();
            let rows = t.rows.forward(x.action_rows.clone()).reshape([
                b,
                n,
                ACTION_ROWS * t.rows.weight.dims()[1],
            ]);
            a = a + t.action.forward(rows);
        }
        let c = relu(self.card2.forward(relu(c)));
        let table = masked_mean(c.clone(), x.table_mask.clone());
        let deck = masked_mean(c, x.deck_mask.clone());
        let l = relu(
            self.linger2
                .forward(relu(self.linger1.forward(x.lingering.clone()))),
        );
        let lingering = masked_mean(l, x.linger_mask.clone());
        let s = Tensor::cat(vec![table, deck, lingering, x.globals.clone()], 1);
        let s = relu(self.state2.forward(relu(self.state1.forward(s))));
        let h = relu(a + self.act_state.forward(s.clone()).unsqueeze_dim(1));
        let logits: Tensor<2> = self.act_out.forward(h).squeeze_dim(2);
        let logits = logits + (x.action_mask.clone() - 1.0) * 1e9;
        let value: Tensor<1> = self.value.forward(s).tanh().squeeze_dim(1);
        (logits, value)
    }

    /// Saves the weights to `path` (a burnpack file). The file is written
    /// next to it and renamed into place, so a bot loading `path` while
    /// training saves never reads half a file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = self
            .clone()
            .into_record()
            .into_bytes()
            .map_err(|e| e.to_string())?;
        let partial = path.with_extension("partial");
        std::fs::write(&partial, &bytes[..]).map_err(|e| format!("{}: {e}", partial.display()))?;
        std::fs::rename(&partial, path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// A network with the weights saved at `path`, read into memory at
    /// once (the file may be replaced afterwards).
    pub fn load(path: &Path, device: &Device) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_bytes(bytes, device).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// A network from the bytes of a saved file (the browser has no files).
    /// The file does not record the widths: each of `Widths::ALL` is tried
    /// until the weights fit, then each for a file saved before the card
    /// text was read (`with_card_text`).
    pub fn from_bytes(bytes: Vec<u8>, device: &Device) -> Result<Self, String> {
        let record =
            burn::store::ModuleRecord::from_bytes(burn::tensor::Bytes::from_bytes_vec(bytes))
                .map_err(|e| e.to_string())?;
        let mut first_error = None;
        for card_f in [CARD_F, CARD_F - TEXT_F] {
            for w in Widths::ALL {
                let net = Net::for_card_vectors(device, w, card_f);
                match net.try_load_record(record.clone()) {
                    Ok(net) if card_f == CARD_F => return Ok(net),
                    Ok(net) => return Ok(net.with_card_text()),
                    Err(e) => {
                        first_error.get_or_insert(e.to_string());
                    }
                }
            }
        }
        Err(first_error.unwrap_or_default())
    }
}

/// The CPU for networks as tensors (burn's pure-Rust `flex` backend).
/// Bots play with a [`Judge`] instead.
pub fn cpu() -> Device {
    Device::flex()
}

/// The training device called `name`: `cpu`, `cuda` (the first NVIDIA GPU)
/// or `cuda:<n>`. A GPU this build or this machine does not have is an
/// error here; burn would panic at its first use.
pub fn device(name: &str) -> Result<Device, String> {
    if name == "cpu" {
        return Ok(cpu());
    }
    let index = match name.strip_prefix("cuda") {
        Some("") => Some(0),
        Some(rest) => rest.strip_prefix(':').and_then(|n| n.parse().ok()),
        None => None,
    };
    match index {
        Some(index) => cuda(index),
        None => Err("expected cpu, cuda or cuda:<n>".to_string()),
    }
}

#[cfg(feature = "cuda")]
fn cuda(index: usize) -> Result<Device, String> {
    let found = Device::enumerate(burn::tensor::DeviceType::Cuda).len();
    if index < found {
        Ok(Device::cuda(index))
    } else {
        Err(format!(
            "no NVIDIA GPU number {index}: the CUDA driver lists {found}"
        ))
    }
}

#[cfg(not(feature = "cuda"))]
fn cuda(_index: usize) -> Result<Device, String> {
    Err("this build has no GPU support (build with --features cuda)".to_string())
}

/// A bot that plays by the network's policy: the most likely action, or
/// with a `temperature` above 0 one drawn from the softmax of the logits
/// divided by it (self-play explores this way).
#[derive(Debug, Clone)]
pub struct NeuralPlayer {
    judge: Judge,
    temperature: f32,
    rng: ChaCha8Rng,
}

impl NeuralPlayer {
    pub fn new(judge: Judge, temperature: f32, seed: u64) -> Self {
        Self {
            judge,
            temperature,
            rng: ChaCha8Rng::seed_from_u64(seed),
        }
    }

    /// The logits of `view`'s legal actions and the value of the position
    /// for the decider.
    pub fn evaluate(&mut self, view: &PlayerView) -> (Vec<f32>, f32) {
        self.judge.judge(&decision(view), view.shared())
    }
}

/// The option to take given its `logits`: the highest, or with a
/// `temperature` above 0 one drawn from the softmax of the logits divided
/// by it.
pub fn pick(logits: &[f32], temperature: f32, rng: &mut ChaCha8Rng) -> usize {
    if temperature <= 0.0 {
        (0..logits.len())
            .max_by(|&a, &b| logits[a].total_cmp(&logits[b]))
            .expect("a decision has options")
    } else {
        let top = logits.iter().copied().fold(f32::MIN, f32::max);
        let weights: Vec<f32> = logits
            .iter()
            .map(|x| ((x - top) / temperature).exp())
            .collect();
        let total: f32 = weights.iter().sum();
        let mut pick = (rng.next_u64() as f64 / u64::MAX as f64) as f32 * total;
        let mut chosen = weights.len() - 1;
        for (i, w) in weights.iter().enumerate() {
            if pick < *w {
                chosen = i;
                break;
            }
            pick -= w;
        }
        chosen
    }
}

impl Player for NeuralPlayer {
    fn choose(&mut self, view: &PlayerView) -> Action {
        let (logits, _) = self.evaluate(view);
        let best = pick(&logits, self.temperature, &mut self.rng);
        view.actions()[best].clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `x` [.., cards at its end] without the text numbers of each card.
    fn without_text(x: Tensor<3>, cards: usize) -> Tensor<3> {
        let [b, n, f] = x.dims();
        let mut parts = Vec::new();
        let mut from = 0;
        for card in 0..cards {
            let text = f - (cards - card) * CARD_F + TEXT_START;
            parts.push(x.clone().slice([0..b, 0..n, from..text]));
            from = text + TEXT_F;
        }
        parts.push(x.slice([0..b, 0..n, from..f]));
        Tensor::cat(parts, 2)
    }

    /// Networks saved before the card text was read load and judge every
    /// position as they did, at every width.
    #[test]
    fn an_old_network_plays_as_before() {
        let device = cpu();
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        // Any numbers do: the layout is what is tested.
        let mut numbers = |rows: usize, f: usize| -> Vec<f32> {
            (0..rows * f)
                .map(|_| (rng.next_u64() % 2001) as f32 / 1000.0 - 1.0)
                .collect()
        };
        let mut e = Encoded {
            cards: numbers(9, CARD_F),
            globals: numbers(1, GLOBAL_F),
            actions: numbers(6, ACTION_F),
            lingering: numbers(3, LINGER_F),
            card_rows: (1..10).collect(),
            action_rows: (0..6 * ACTION_ROWS as u32).collect(),
        };
        for (i, card) in e.cards.chunks_mut(CARD_F).enumerate() {
            card[DECK_FLAG] = f32::from(i > 5);
        }
        let x = Inputs::new(&[e], &device);
        let old_x = Inputs {
            cards: without_text(x.cards.clone(), 1),
            lingering: without_text(x.lingering.clone(), LINGER_CARDS),
            actions: without_text(x.actions.clone(), ACTION_CARDS),
            ..x.clone()
        };
        for w in Widths::ALL {
            let old = Net::for_card_vectors(&device, w, CARD_F - TEXT_F);
            let bytes = old.clone().into_record().into_bytes().unwrap();
            let new = Net::from_bytes(bytes.to_vec(), &device).unwrap();
            assert_eq!(new.widths(), w);
            let list = |(p, v): (Tensor<2>, Tensor<1>)| {
                let mut all = p.into_data().try_to_vec::<f32>().unwrap();
                all.extend(v.into_data().try_to_vec::<f32>().unwrap());
                all
            };
            let (before, after) = (list(old.forward(&old_x)), list(new.forward(&x)));
            for (a, b) in before.iter().zip(&after) {
                assert!((a - b).abs() < 1e-4, "{before:?} {after:?}");
            }
            // Saved again, it is a network of today.
            let bytes = new.into_record().into_bytes().unwrap();
            let again = Net::from_bytes(bytes.to_vec(), &device).unwrap();
            assert_eq!(list(again.forward(&x)), after);
        }
    }

    fn rows(net: &Net) -> Vec<f32> {
        let t = net.cards.as_ref().expect("a card table");
        t.rows.weight.val().into_data().try_to_vec::<f32>().unwrap()
    }

    #[test]
    fn remapping_moves_card_rows_and_zeroes_new_cards() {
        let device = cpu();
        let net = Net::with_widths(&device, Widths::CARDS);
        let dim = Widths::CARDS.cards;
        let before = rows(&net);
        let row = |v: &[f32], r: usize| v[r * dim..(r + 1) * dim].to_vec();
        // Row 0 stays, a new card takes row 1, the old row 1 moves to 2.
        let after = rows(&net.remap_card_rows(&[Some(0), None, Some(1)]));
        assert_eq!(row(&after, 0), row(&before, 0));
        assert!(row(&after, 1).iter().all(|&x| x == 0.0));
        assert_eq!(row(&after, 2), row(&before, 1));
        assert_eq!(row(&after, 3), row(&before, 3), "past the map: unchanged");
    }
}
