//! The network as the bots run it: `Net::forward` for one decision, on
//! plain numbers on the CPU. It gives the same answers (`tests/neural.rs`)
//! about ten times faster, because it knows two things a tensor library
//! does not:
//! - what the per-card net makes of a card depends on that card's vector
//!   only, and from one position of a search to the next nearly all cards
//!   are the same, so the results are kept;
//! - most numbers a layer reads are zero (flags, and what `relu` cut off),
//!   and a zero adds nothing.

use std::collections::HashMap;
use std::sync::Arc;

use burn::nn::Linear;

use crate::encode::{ACTION_F, ACTION_ROWS, CARD_F, DECK_FLAG, Encoded, LINGER_F};
use crate::neural::{CardTable, Net};

/// Card results kept before starting over: a few megabytes, more than one
/// game needs.
const KEPT_CARDS: usize = 2048;

struct Layer {
    /// One row of `bias.len()` weights per input.
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Layer {
    fn new(l: &Linear) -> Self {
        let numbers = |d: burn::tensor::TensorData| d.try_to_vec::<f32>().expect("f32 weights");
        Self {
            weights: numbers(l.weight.val().into_data()),
            bias: numbers(
                l.bias
                    .as_ref()
                    .expect("every layer has a bias")
                    .val()
                    .into_data(),
            ),
        }
    }

    /// `out` = the layer's answer to `input`.
    fn forward(&self, input: impl IntoIterator<Item = f32>, out: &mut Vec<f32>) {
        out.clear();
        out.extend_from_slice(&self.bias);
        let mut waiting = [(0.0, &self.weights[..0]); 4];
        let mut n = 0;
        for (x, row) in input.into_iter().zip(self.weights.chunks_exact(out.len())) {
            if x == 0.0 {
                continue;
            }
            waiting[n] = (x, row);
            n += 1;
            // Four rows at once: `out` is read and written a quarter as often.
            if n == 4 {
                let [(a, ra), (b, rb), (c, rc), (d, rd)] = waiting;
                for ((((o, a_), b_), c_), d_) in out.iter_mut().zip(ra).zip(rb).zip(rc).zip(rd) {
                    *o += a * a_ + b * b_ + c * c_ + d * d_;
                }
                n = 0;
            }
        }
        for &(x, row) in &waiting[..n] {
            for (o, w) in out.iter_mut().zip(row) {
                *o += x * w;
            }
        }
    }

    fn forward_relu(&self, input: impl IntoIterator<Item = f32>, out: &mut Vec<f32>) {
        self.forward(input, out);
        out.iter_mut().for_each(|x| *x = x.max(0.0));
    }
}

/// A network's card table, worked out ahead: what each row adds to the
/// first card layer, and in each of an action's places to the action layer.
struct Table {
    card: Vec<f32>,
    action: [Vec<f32>; ACTION_ROWS],
}

impl Table {
    fn new(t: &CardTable) -> Self {
        let rows = t.rows.weight.val();
        let [_, dim] = rows.dims();
        let rows = rows.into_data().try_to_vec::<f32>().expect("f32 rows");
        let (card, action) = (Layer::new(&t.card), Layer::new(&t.action));
        let mut out = Vec::new();
        let mut all = |layer: &Layer, place: usize| {
            let mut table = Vec::with_capacity(rows.len() / dim * layer.bias.len());
            for row in rows.chunks_exact(dim) {
                let before = std::iter::repeat_n(0.0, place * dim);
                layer.forward(before.chain(row.iter().copied()), &mut out);
                // The bias counts once, with the first place.
                if place > 0 {
                    out.iter_mut().zip(&layer.bias).for_each(|(o, b)| *o -= b);
                }
                table.extend_from_slice(&out);
            }
            table
        };
        Self {
            card: all(&card, 0),
            action: std::array::from_fn(|place| all(&action, place)),
        }
    }
}

/// Row `row` of a table whose rows are `width` long.
fn row(table: &[f32], row: u32, width: usize) -> &[f32] {
    &table[row as usize * width..][..width]
}

struct Layers {
    card1: Layer,
    card2: Layer,
    linger1: Layer,
    linger2: Layer,
    state1: Layer,
    state2: Layer,
    act: Layer,
    act_state: Layer,
    act_out: Layer,
    value: Layer,
    table: Option<Table>,
}

/// A card vector, its table row, and what the per-card net made of them.
struct Kept {
    row: u32,
    vector: Vec<f32>,
    result: Vec<f32>,
}

/// A network ready to judge decisions. Clones share the weights, each with
/// its own memory of cards; that memory never changes an answer.
pub struct Judge {
    layers: Arc<Layers>,
    /// By the hash of the vector and the row.
    cards: HashMap<u64, Kept>,
}

impl Clone for Judge {
    fn clone(&self) -> Self {
        Self {
            layers: self.layers.clone(),
            cards: HashMap::new(),
        }
    }
}

impl std::fmt::Debug for Judge {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Judge").finish_non_exhaustive()
    }
}

impl From<&Net> for Judge {
    fn from(net: &Net) -> Self {
        Self {
            layers: Arc::new(Layers {
                card1: Layer::new(&net.card1),
                card2: Layer::new(&net.card2),
                linger1: Layer::new(&net.linger1),
                linger2: Layer::new(&net.linger2),
                state1: Layer::new(&net.state1),
                state2: Layer::new(&net.state2),
                act: Layer::new(&net.act),
                act_state: Layer::new(&net.act_state),
                act_out: Layer::new(&net.act_out),
                value: Layer::new(&net.value),
                table: net.cards.as_ref().map(Table::new),
            }),
            cards: HashMap::new(),
        }
    }
}

/// A quick hash of a card vector and its row, four numbers at a time.
fn hash(v: &[f32], row: u32) -> u64 {
    const M: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut lanes = [1 + (u64::from(row) << 3), 2, 3, 4];
    let mix = |lane: &mut u64, x: f32| {
        *lane = (lane.rotate_left(23) ^ u64::from(x.to_bits())).wrapping_mul(M);
    };
    let (fours, rest) = v.as_chunks::<4>();
    for four in fours {
        for (lane, &x) in lanes.iter_mut().zip(four) {
            mix(lane, x);
        }
    }
    for (lane, &x) in lanes.iter_mut().zip(rest) {
        mix(lane, x);
    }
    lanes
        .iter()
        .fold(0, |h, l| (h ^ l ^ (l >> 32)).wrapping_mul(M))
}

fn add(sum: &mut [f32], x: &[f32]) {
    for (s, x) in sum.iter_mut().zip(x) {
        *s += x;
    }
}

impl Judge {
    /// The logits of the decision's options and its value for the decider,
    /// -1 to 1.
    pub fn judge(&mut self, decision: &Encoded) -> (Vec<f32>, f32) {
        let layers = self.layers.clone();
        let l = &*layers;
        let (mut x, mut y) = (Vec::new(), Vec::new());

        // The means of the cards in play and of the viewer's own Deck.
        let card = l.card2.bias.len();
        let (mut table, mut deck) = (vec![0.0; card], vec![0.0; card]);
        let (mut in_play, mut in_deck) = (0, 0);
        for (i, v) in decision.cards.as_chunks::<CARD_F>().0.iter().enumerate() {
            let (sum, count) = match v[DECK_FLAG] == 1.0 {
                true => (&mut deck, &mut in_deck),
                false => (&mut table, &mut in_play),
            };
            *count += 1;
            // Without a table the row makes no difference.
            let card_row = l.table.as_ref().map_or(0, |_| decision.card_rows[i]);
            let key = hash(v, card_row);
            match self.cards.get(&key) {
                Some(kept) if kept.row == card_row && kept.vector == v => add(sum, &kept.result),
                _ => {
                    l.card1.forward(v.iter().copied(), &mut x);
                    if let Some(t) = &l.table {
                        add(&mut x, row(&t.card, card_row, card));
                    }
                    l.card2.forward_relu(x.iter().map(|x| x.max(0.0)), &mut y);
                    add(sum, &y);
                    if self.cards.len() >= KEPT_CARDS {
                        self.cards.clear();
                    }
                    let kept = Kept {
                        row: card_row,
                        vector: v.to_vec(),
                        result: y.clone(),
                    };
                    self.cards.insert(key, kept);
                }
            }
        }
        let mut lingering = vec![0.0; l.linger2.bias.len()];
        for v in decision.lingering.as_chunks::<LINGER_F>().0 {
            l.linger1.forward_relu(v.iter().copied(), &mut x);
            l.linger2.forward_relu(x.iter().copied(), &mut y);
            add(&mut lingering, &y);
        }
        let mean = |sum: Vec<f32>, n: usize| {
            let n = n.max(1) as f32;
            sum.into_iter().map(move |s| s / n)
        };

        let read = mean(table, in_play)
            .chain(mean(deck, in_deck))
            .chain(mean(lingering, decision.lingering_count()))
            .chain(decision.globals.iter().copied());
        l.state1.forward_relu(read, &mut x);
        let mut state = Vec::new();
        l.state2.forward_relu(x.iter().copied(), &mut state);

        let mut from_state = Vec::new();
        l.act_state.forward(state.iter().copied(), &mut from_state);
        let logits = decision
            .actions
            .as_chunks::<ACTION_F>()
            .0
            .iter()
            .enumerate()
            .map(|(i, v)| {
                l.act.forward(v.iter().copied(), &mut x);
                if let Some(t) = &l.table {
                    let rows = &decision.action_rows[i * ACTION_ROWS..][..ACTION_ROWS];
                    for (table, &r) in t.action.iter().zip(rows) {
                        add(&mut x, row(table, r, from_state.len()));
                    }
                }
                add(&mut x, &from_state);
                l.act_out.forward(x.iter().map(|x| x.max(0.0)), &mut y);
                y[0]
            })
            .collect();
        l.value.forward(state.iter().copied(), &mut y);
        (logits, y[0].tanh())
    }
}
