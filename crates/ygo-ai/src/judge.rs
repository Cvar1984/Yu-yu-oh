//! The network as the bots run it: `Net::forward` for one decision, on
//! plain numbers on the CPU. It gives the same answers (`tests/neural.rs`)
//! many times faster, because it knows what a tensor library does not:
//! - what a card adds to the first layer behind the cards depends on that
//!   card's key only (`CardKey`), and from one position of a search to the
//!   next nearly all cards are the same: each card's sum is kept and added,
//!   never worked out again. The same holds for the cards an action names;
//! - searches of one game meet the same positions again: whole answers are
//!   kept too;
//! - most numbers a layer reads are zero (flags, and what `relu` cut off),
//!   and a zero adds nothing.

use std::collections::HashMap;
use std::hash::Hasher;
use std::sync::Arc;

use burn::nn::Linear;
use ygo_engine::{QuickHash, QuickHasher, Shared};

use crate::encode::{
    ACTION_CARDS, ACTION_HEAD, ACTION_ROWS, CARD_F, CardKey, Decision, Facts, LINGER_F, LINGER_HEAD,
};
use crate::neural::{CardTable, Net};

/// Cards kept before starting over: a few megabytes, more than one game
/// needs.
const KEPT_CARDS: usize = 2048;

/// Answers kept before starting over.
const KEPT_ANSWERS: usize = 16384;

/// Outputs worked out together: as many as a processor holds in its vector
/// registers (8 of 8 with AVX, 16 of 4 on ARM), so that a sum stays there.
const TILE: usize = 64;

/// `a * b + c`, in one instruction where the processor has it. Elsewhere
/// that would be a slow call.
#[inline(always)]
fn mul_add(a: f32, b: f32, c: f32) -> f32 {
    if cfg!(any(target_feature = "fma", target_arch = "aarch64")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// `out` += `x`.
fn add(out: &mut [f32], x: &[f32]) {
    for (o, x) in out.iter_mut().zip(x) {
        *o += x;
    }
}

/// `out` += `x` * `by`.
fn add_scaled(out: &mut [f32], x: &[f32], by: f32) {
    for (o, x) in out.iter_mut().zip(x) {
        *o = mul_add(*x, by, *o);
    }
}

struct Layer {
    /// Tile by tile, `TILE` weights per input: a tile's weights lie in the
    /// order they are read. The last tile is filled up with zeros.
    weights: Vec<[f32; TILE]>,
    bias: Vec<f32>,
    inputs: usize,
}

impl Layer {
    fn new(l: &Linear) -> Self {
        let numbers = |d: burn::tensor::TensorData| d.try_to_vec::<f32>().expect("f32 weights");
        let bias = l.bias.as_ref().expect("every layer has a bias").val();
        let bias = numbers(bias.into_data());
        let rows = numbers(l.weight.val().into_data());
        let mut weights = Vec::new();
        for tile in 0..bias.len().div_ceil(TILE) {
            for row in rows.chunks_exact(bias.len()) {
                let part = &row[tile * TILE..bias.len().min((tile + 1) * TILE)];
                let mut full = [0.0; TILE];
                full[..part.len()].copy_from_slice(part);
                weights.push(full);
            }
        }
        Self {
            weights,
            inputs: rows.len() / bias.len(),
            bias,
        }
    }

    /// `out` += the weights times `input`, which starts at input `from`.
    fn add_to(&self, from: usize, input: &[f32], out: &mut [f32]) {
        let mut at = [0u32; 1024];
        let mut n = 0;
        for (i, x) in input.iter().enumerate() {
            at[n] = i as u32;
            n += usize::from(*x != 0.0);
        }
        let tiles = self.weights.chunks_exact(self.inputs);
        for (out, weights) in out.chunks_mut(TILE).zip(tiles) {
            let weights = &weights[from..][..input.len()];
            let mut sum = [0.0; TILE];
            sum[..out.len()].copy_from_slice(out);
            for &i in &at[..n] {
                let (x, row) = (input[i as usize], &weights[i as usize]);
                for (s, w) in sum.iter_mut().zip(row) {
                    *s = mul_add(x, *w, *s);
                }
            }
            out.copy_from_slice(&sum[..out.len()]);
        }
    }

    /// The layer's answer to `input`.
    fn forward(&self, input: &[f32]) -> Vec<f32> {
        let mut out = self.bias.clone();
        self.add_to(0, input, &mut out);
        out
    }

    fn forward_relu(&self, input: &[f32]) -> Vec<f32> {
        let mut out = self.forward(input);
        relu(&mut out);
        out
    }
}

/// A layer with one output.
struct Last {
    weights: Vec<f32>,
    bias: f32,
}

impl Last {
    fn new(l: &Linear) -> Self {
        let layer = Layer::new(l);
        Self {
            weights: layer.weights.iter().map(|w| w[0]).collect(),
            bias: layer.bias[0],
        }
    }

    /// The answer to the sum of `a` and `b`, cut off below zero.
    fn forward_relu_of(&self, a: &[f32], b: &[f32]) -> f32 {
        let mut sums = [0.0; 32];
        let input = a.as_chunks::<32>().0.iter().zip(b.as_chunks::<32>().0);
        for ((a, b), w) in input.zip(self.weights.as_chunks::<32>().0) {
            for i in 0..32 {
                sums[i] = mul_add((a[i] + b[i]).max(0.0), w[i], sums[i]);
            }
        }
        self.bias + sums.iter().sum::<f32>()
    }
}

fn relu(x: &mut [f32]) {
    x.iter_mut().for_each(|x| *x = x.max(0.0));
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
        let all = |layer: &Layer, place: usize| {
            let mut table = Vec::with_capacity(rows.len() / dim * layer.bias.len());
            for row in rows.chunks_exact(dim) {
                // The bias counts once, with the first place.
                let mut out = match place {
                    0 => layer.bias.clone(),
                    _ => vec![0.0; layer.bias.len()],
                };
                layer.add_to(place * dim, row, &mut out);
                table.extend(out);
            }
            table
        };
        let (card, action) = (Layer::new(&t.card), Layer::new(&t.action));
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
    act_out: Last,
    value: Last,
    table: Option<Table>,
}

/// Rows of numbers kept by a card's key.
struct Kept {
    rows: HashMap<u128, u32, QuickHash>,
    numbers: Vec<f32>,
    width: usize,
}

impl Kept {
    fn new(width: usize) -> Self {
        Self {
            rows: HashMap::default(),
            numbers: Vec::new(),
            width,
        }
    }

    fn get(&mut self, key: u128, work: impl FnOnce() -> Vec<f32>) -> &[f32] {
        let at = match self.rows.get(&key) {
            Some(&at) => at,
            None => {
                if self.rows.len() >= KEPT_CARDS {
                    self.rows.clear();
                    self.numbers.clear();
                }
                let at = self.rows.len() as u32;
                self.numbers.extend(work());
                self.rows.insert(key, at);
                at
            }
        };
        row(&self.numbers, at, self.width)
    }
}

/// A network ready to judge decisions of one card pool. Clones share the
/// weights, each with its own memory; that memory never changes an answer.
pub struct Judge {
    layers: Arc<Layers>,
    /// What a card adds to the first state layer.
    cards: Kept,
    /// What a card adds to the action layer in each of an action's places.
    named: [Kept; ACTION_CARDS],
    /// Whole answers, by two hashes of the decision.
    answers: HashMap<u128, (Vec<f32>, f32), QuickHash>,
}

impl Judge {
    fn with(layers: Arc<Layers>) -> Self {
        Self {
            cards: Kept::new(layers.state1.bias.len()),
            named: std::array::from_fn(|_| Kept::new(layers.act.bias.len())),
            answers: HashMap::default(),
            layers,
        }
    }
}

impl Clone for Judge {
    fn clone(&self) -> Self {
        Self::with(self.layers.clone())
    }
}

impl std::fmt::Debug for Judge {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Judge").finish_non_exhaustive()
    }
}

impl From<&Net> for Judge {
    fn from(net: &Net) -> Self {
        Self::with(Arc::new(Layers {
            card1: Layer::new(&net.card1),
            card2: Layer::new(&net.card2),
            linger1: Layer::new(&net.linger1),
            linger2: Layer::new(&net.linger2),
            state1: Layer::new(&net.state1),
            state2: Layer::new(&net.state2),
            act: Layer::new(&net.act),
            act_state: Layer::new(&net.act_state),
            act_out: Last::new(&net.act_out),
            value: Last::new(&net.value),
            table: net.cards.as_ref().map(Table::new),
        }))
    }
}

/// Two hashes of everything `d` says, as one number: too long for two
/// decisions ever to share one.
fn hash(d: &Decision) -> u128 {
    let mut lanes = [QuickHasher::default(), QuickHasher::default()];
    lanes[1].write_u64(1);
    let mut mix = |x: u128| {
        lanes[0].write_u128(x);
        lanes[1].write_u64((x >> 64) as u64 ^ (x as u64).rotate_left(32));
        lanes[1].write_u64(x as u64);
    };
    let mut numbers = |v: &[f32]| {
        for four in v.chunks(4) {
            mix(four
                .iter()
                .fold(1, |all, x| all << 32 | u128::from(x.to_bits())));
        }
    };
    numbers(&d.globals);
    numbers(&d.heads);
    for (head, _) in &d.lingering {
        numbers(head);
    }
    for (_, cards) in &d.lingering {
        for c in cards {
            mix(c.map_or(u128::MAX, CardKey::packed));
        }
    }
    for c in d.cards.iter().chain(&d.named) {
        mix(c.packed());
    }
    for ends in &d.ends {
        mix(ends.iter().fold(0, |all, &x| all << 32 | u128::from(x)));
    }
    mix(d.cards.len() as u128);
    u128::from(lanes[0].finish()) << 64 | u128::from(lanes[1].finish())
}

impl Judge {
    /// The logits of the decision's options and its value for the decider,
    /// -1 to 1. `shared` is the card pool the decision was encoded with.
    pub fn judge(&mut self, d: &Decision, shared: &Shared) -> (Vec<f32>, f32) {
        let key = hash(d);
        if let Some(answer) = self.answers.get(&key) {
            return answer.clone();
        }
        let answer = self.work_out(d, Facts::of(shared));
        if self.answers.len() >= KEPT_ANSWERS {
            self.answers.clear();
        }
        self.answers.insert(key, answer.clone());
        answer
    }

    fn work_out(&mut self, d: &Decision, facts: &Facts) -> (Vec<f32>, f32) {
        let l = &*self.layers;
        let (card, linger) = (l.card2.bias.len(), l.linger2.bias.len());

        // The first state layer reads the means of the cards in play and of
        // the viewer's own Deck, of the lingering effects, and the game.
        let mut state = l.state1.bias.clone();
        let mut deck = vec![0.0; state.len()];
        let mut play = vec![0.0; state.len()];
        let mut in_deck = 0;
        for c in &d.cards {
            let from = if c.in_deck() { card } else { 0 };
            let kept = self.cards.get(c.packed(), || {
                let mut vector = [0.0; CARD_F];
                c.write(facts, &mut vector);
                let mut x = l.card1.forward(&vector);
                if let Some(t) = &l.table {
                    add(&mut x, row(&t.card, c.row, card));
                }
                relu(&mut x);
                let mut out = vec![0.0; l.state1.bias.len()];
                l.state1.add_to(from, &l.card2.forward_relu(&x), &mut out);
                out
            });
            in_deck += usize::from(c.in_deck());
            add(if c.in_deck() { &mut deck } else { &mut play }, kept);
        }
        let share = |n: usize| 1.0 / n.max(1) as f32;
        add_scaled(&mut state, &play, share(d.cards.len() - in_deck));
        add_scaled(&mut state, &deck, share(in_deck));
        let mut lingering = vec![0.0; linger];
        for (head, cards) in &d.lingering {
            let mut vector = [0.0; LINGER_F];
            let (first, rest) = vector.split_at_mut(LINGER_HEAD);
            first.copy_from_slice(head);
            for (out, c) in rest.as_chunks_mut::<CARD_F>().0.iter_mut().zip(cards) {
                if let Some(c) = c {
                    c.write(facts, out);
                }
            }
            let x = l.linger1.forward_relu(&vector);
            add(&mut lingering, &l.linger2.forward_relu(&x));
        }
        let by = share(d.lingering.len());
        lingering.iter_mut().for_each(|x| *x *= by);
        l.state1.add_to(2 * card, &lingering, &mut state);
        l.state1.add_to(2 * card + linger, &d.globals, &mut state);
        relu(&mut state);
        let state = l.state2.forward_relu(&state);

        let from_state = l.act_state.forward(&state);
        let heads = d.heads.as_chunks::<ACTION_HEAD>().0.iter();
        let rows = d.action_rows.as_chunks::<ACTION_ROWS>().0;
        let logits = heads
            .zip(d.action_cards())
            .zip(rows)
            .map(|((head, cards), rows)| {
                let mut x = l.act.bias.clone();
                l.act.add_to(0, head, &mut x);
                for (place, (cards, kept)) in cards.iter().zip(&mut self.named).enumerate() {
                    let by = share(cards.len());
                    for c in *cards {
                        let from = ACTION_HEAD + place * CARD_F;
                        let adds = kept.get(c.packed(), || {
                            let mut vector = [0.0; CARD_F];
                            c.write(facts, &mut vector);
                            let mut out = vec![0.0; l.act.bias.len()];
                            l.act.add_to(from, &vector, &mut out);
                            out
                        });
                        add_scaled(&mut x, adds, by);
                    }
                }
                if let Some(t) = &l.table {
                    for (table, &r) in t.action.iter().zip(rows) {
                        add(&mut x, row(table, r, from_state.len()));
                    }
                }
                l.act_out.forward_relu_of(&x, &from_state)
            })
            .collect();
        let none = [0.0; 1024];
        let value = l.value.forward_relu_of(&state, &none[..state.len()]);
        (logits, value.tanh())
    }
}
