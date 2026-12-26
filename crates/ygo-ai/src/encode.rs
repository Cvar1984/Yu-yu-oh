//! What the neural network sees (M6, `docs/m6-plan.md`): a decision turned
//! into numbers, from the decider's `PlayerView` only, so no hidden card
//! ever reaches it.
//!
//! - every card the viewer can see (or knows is there, face-down or in a
//!   hidden hand) is a `CARD_F` vector of its features, never its id, so a
//!   ban list change or a new script does not break a trained model;
//! - the game is a `GLOBAL_F` vector: Life Points, turn, phase, decision,
//!   window, zone counts, the chain;
//! - every legal action is an `ACTION_F` vector: its kind and details,
//!   then the card vectors of its subject, its targets and its costs;
//! - every lingering effect (Swords' lock, Change of Heart's return, a
//!   stat change until the End Phase) is a `LINGER_F` vector.
//!
//! The viewer's own Deck is among the cards, by contents only (place
//! "Deck", never its order); cards they remember show as known
//! (`ygo-engine/src/memory.rs`); a monster's Type is its current one; the
//! house rules are part of the game vector.
//!
//! Each block has a fixed width: Types, attributes and tags have reserved
//! slots, so a slot's meaning never shifts.
//!
//! Beside the features, each card vector and each action carries card
//! rows (Network v2, `docs/network-v2-plan.md`): a card's row is its index
//! in the engine's pool plus 1, so a network can learn each card by itself;
//! 0 means unknown (a hidden card) or none. The pool holds the cards and
//! Tokens sorted by id, so a card added to or removed from the data moves
//! the rows of the cards after it, and a trained card table no longer fits:
//! `tests/encode.rs` pins the pool's order. A network without a card table
//! ignores the rows.

use std::sync::Arc;

use ygo_data::{CardId, CardKind, HandLimitCheck};
use ygo_engine::{
    Action, BattleStep, CardStats, ChainView, DecisionKind, EffectKind, InstanceId, Lingering,
    LingeringKind, Observation, Phase, Place, PlayerView, Position, Shared, SpellTrapType, Tag,
    VisibleCard, WindowKind,
};

use crate::meaning::{self, MEANING_F};

/// The official monster Types; any other Type takes the last slot.
pub(crate) const RACES: [&str; 26] = [
    "Aqua",
    "Beast",
    "Beast-Warrior",
    "Creator-God",
    "Cyberse",
    "Dinosaur",
    "Divine-Beast",
    "Dragon",
    "Fairy",
    "Fiend",
    "Fish",
    "Illusion",
    "Insect",
    "Machine",
    "Plant",
    "Psychic",
    "Pyro",
    "Reptile",
    "Rock",
    "Sea Serpent",
    "Spellcaster",
    "Thunder",
    "Warrior",
    "Winged Beast",
    "Wyrm",
    "Zombie",
];
pub(crate) const ATTRIBUTES: [&str; 7] =
    ["DARK", "DIVINE", "EARTH", "FIRE", "LIGHT", "WATER", "WIND"];
/// Slots kept for tags (`Tag::ALL` grows at its end).
const TAG_SLOTS: usize = 32;
/// Answer options told apart (`Action::Answer`); later ones share the last.
const OPTION_SLOTS: usize = 8;
/// Slots kept for lingering effect kinds.
const LINGER_SLOTS: usize = 32;

/// Where a card is, for the encoding: the observation's places, plus the
/// viewer's own Deck.
#[derive(Clone, Copy)]
enum At {
    Seen(Place),
    Deck,
}

/// The place, side and position numbers at the end of every card vector.
const PLACE_F: usize = 10 + 2 + 5;

/// The cards a card names: how many, monsters, Spells and Traps, Extra
/// Deck cards, and the monsters' mean Level, ATK and DEF.
const NAMED_F: usize = 4 + 3;

/// What a card does (`meaning`) and names: the numbers just before its
/// place. Networks trained before them load with these at weight zero
/// (`Net::from_bytes`).
pub const TEXT_F: usize = MEANING_F + NAMED_F;

/// Within a card vector: its current ATK, then DEF.
const NOW: usize = 2 + 6 + 7 + 3;

/// Within a card vector: its current Type.
const RACE: usize = NOW + 2 + ATTRIBUTES.len() + 1;

/// Within a card vector: where the `TEXT_F` numbers start.
pub const TEXT_START: usize = CARD_F - PLACE_F - TEXT_F;

/// Within a card vector: the flag of the place "the viewer's own Deck".
pub const DECK_FLAG: usize = CARD_F - PLACE_F + 9;

/// Numbers per card.
pub const CARD_F: usize = 2 // known, hidden
    + 6 // kind
    + 7 // Spell/Trap subtype
    + 5 // Level, printed ATK and DEF, current ATK and DEF
    + ATTRIBUTES.len() + 1
    + RACES.len() + 1
    + 4 // Flip, Token, Extra Deck, scripted
    + 7 // effects of each kind
    + 3 // fastest speed, once per turn, Damage Step
    + 15 // continuous hooks, targets, costs
    + TAG_SLOTS
    + TEXT_F
    + 10 // place (with the viewer's Deck)
    + 2 // the viewer's, the opponent's
    + 5; // position

/// Numbers for the house rules, the last of the game vector.
const RULES_F: usize = 25;

/// Within the game vector: the cards in the viewer's own Deck.
const OWN_DECK_COUNT: usize = 2 + 2 + 9 + 7 + 9 + 1 + 1;

/// Within an action vector: how many targets it has.
const TARGET_COUNT: usize = 14 + 1 + 5 + 1 + OPTION_SLOTS;

/// Numbers for the game.
pub const GLOBAL_F: usize = 2 // Life Points
    + 2 // turn, the viewer's turn
    + 9 // phase
    + 7 // decision kind
    + 9 // window kind (or none)
    + 1 // the viewer holds priority
    + 2 * 8 // zone counts, each side
    + 6 // chain, its top link the viewer's, question, revealed, summon pending, lingering
    + RULES_F;

/// Card vectors an action vector and a lingering-effect vector end with.
pub(crate) const ACTION_CARDS: usize = 3;
pub(crate) const LINGER_CARDS: usize = 2;

/// What an action vector starts with, before its cards.
pub const ACTION_HEAD: usize = 14 // kind
    + 1 // face-down
    + 5 // position
    + 1 // effect number
    + OPTION_SLOTS
    + 4; // targets, costs, tributes, a direct attack

/// Numbers per legal action: the head, then the card, its targets (mean)
/// and its costs or tributes (mean).
pub const ACTION_F: usize = ACTION_HEAD + ACTION_CARDS * CARD_F;

/// Rows of a network's card table: row 0 is "unknown or none", card rows
/// follow (index in the pool plus 1); the rest stay unused.
pub const CARD_ROWS: usize = 1024;

/// Card rows per action: its card, its first target, its first cost.
pub const ACTION_ROWS: usize = 3;

/// What a lingering-effect vector starts with, before its cards.
pub const LINGER_HEAD: usize = LINGER_SLOTS
    + 3 // the player it names: the viewer, the opponent, none
    + 2 // ATK and DEF change
    + 2; // turns left, a count (a zone, Standby Phases)

/// Numbers per lingering effect: the head, its source, the card it names.
pub const LINGER_F: usize = LINGER_HEAD + LINGER_CARDS * CARD_F;

/// One decision as numbers. `cards` holds `cards.len() / CARD_F` card
/// vectors; `actions` one vector per legal action, in `view.actions()`
/// order; `lingering` one per lingering effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub cards: Vec<f32>,
    pub globals: Vec<f32>,
    pub actions: Vec<f32>,
    pub lingering: Vec<f32>,
    /// One card row per card vector.
    pub card_rows: Vec<u32>,
    /// `ACTION_ROWS` card rows per action.
    pub action_rows: Vec<u32>,
}

impl Encoded {
    pub fn card_count(&self) -> usize {
        self.cards.len() / CARD_F
    }

    pub fn action_count(&self) -> usize {
        self.actions.len() / ACTION_F
    }

    pub fn lingering_count(&self) -> usize {
        self.lingering.len() / LINGER_F
    }
}

/// Everything a card vector says, in short. Two cards with the same key
/// have the same vector, so what a network makes of a card can be kept by
/// its key (`Judge`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CardKey {
    /// The card row, 0 for a card that cannot be seen.
    pub row: u32,
    /// Its current ATK and DEF.
    now: (i32, i32),
    /// The slot of its current Type, `NO_RACE` for none.
    race: u8,
    place: u8,
    side: u8,
    position: u8,
}

const NO_RACE: u8 = u8::MAX;
const IN_DECK: u8 = 9;

impl CardKey {
    /// Whether it lies in the viewer's own Deck.
    pub fn in_deck(self) -> bool {
        self.place == IN_DECK
    }

    /// The key as one number.
    pub fn packed(self) -> u128 {
        [
            u32::from_le_bytes([self.race, self.place, self.side, self.position]),
            self.now.0 as u32,
            self.now.1 as u32,
            self.row,
        ]
        .iter()
        .fold(0, |all, &x| all << 32 | u128::from(x))
    }

    /// Writes the card vector over `out`, `CARD_F` numbers.
    pub fn write(self, facts: &Facts, out: &mut [f32]) {
        out.copy_from_slice(&facts.vectors[self.row as usize * CARD_F..][..CARD_F]);
        if self.row > 0 {
            out[NOW] = self.now.0 as f32 / 5000.0;
            out[NOW + 1] = self.now.1 as f32 / 5000.0;
        }
        if self.race != NO_RACE {
            out[RACE + usize::from(self.race)] = 1.0;
        }
        let place = &mut out[CARD_F - PLACE_F..];
        place[usize::from(self.place)] = 1.0;
        if self.side > 0 {
            place[9 + usize::from(self.side)] = 1.0;
        }
        place[12 + usize::from(self.position)] = 1.0;
    }
}

/// What never changes about each card of a pool.
pub struct Facts {
    /// Per card row, its vector without what a `CardKey` tells.
    vectors: Vec<f32>,
    /// Per card row, its printed ATK and DEF and the slot of its Type.
    printed: Vec<((i32, i32), u8)>,
}

impl Facts {
    /// The facts of the cards of `shared`, worked out the first time.
    pub fn of(shared: &Shared) -> &Facts {
        let notes = shared.notes.get_or_init(|| Arc::new(Facts::new(shared)));
        notes.downcast_ref().expect("only the encoder takes notes")
    }

    fn new(shared: &Shared) -> Self {
        assert!(shared.pool.len() < CARD_ROWS, "the card table is too small");
        // Row 0: a card that cannot be seen.
        let mut vectors = vec![0.0; CARD_F];
        vectors[1] = 1.0;
        let mut printed = vec![((0, 0), NO_RACE)];
        let enc = CardEncoder { shared };
        for s in shared.pool.iter() {
            enc.unchanging(s, &mut vectors);
            let race = if s.is_monster() {
                race_slot(&s.race)
            } else {
                NO_RACE
            };
            printed.push(((s.atk, s.def), race));
        }
        Self { vectors, printed }
    }
}

fn race_slot(name: &str) -> u8 {
    let known = RACES.iter().position(|r| *r == name);
    known.unwrap_or(RACES.len()) as u8
}

/// One decision in short: its cards by key instead of by vector.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub cards: Vec<CardKey>,
    pub globals: Vec<f32>,
    /// Per lingering effect: its head, its source and the card it names.
    pub lingering: Vec<([f32; LINGER_HEAD], [Option<CardKey>; LINGER_CARDS])>,
    /// `ACTION_HEAD` numbers per action.
    pub heads: Vec<f32>,
    /// The cards the actions name, one action after another.
    pub named: Vec<CardKey>,
    /// Per action, where in `named` its card, its targets and its costs
    /// end; each starts where the one before it ends.
    pub ends: Vec<[u32; ACTION_CARDS]>,
    pub action_rows: Vec<u32>,
}

impl Decision {
    pub fn action_count(&self) -> usize {
        self.ends.len()
    }

    /// Per action, its card, its targets and its costs.
    pub fn action_cards(&self) -> impl Iterator<Item = [&[CardKey]; ACTION_CARDS]> {
        let mut start = 0;
        self.ends.iter().map(move |ends| {
            ends.map(|end| {
                let cards = &self.named[start..end as usize];
                start = end as usize;
                cards
            })
        })
    }

    /// The decision as the numbers a network trains on.
    pub fn full(&self, shared: &Shared) -> Encoded {
        let facts = Facts::of(shared);
        let mut cards = vec![0.0; self.cards.len() * CARD_F];
        for (out, key) in cards
            .as_chunks_mut::<CARD_F>()
            .0
            .iter_mut()
            .zip(&self.cards)
        {
            key.write(facts, out);
        }
        let mut one = [0.0; CARD_F];
        let mut actions = vec![0.0; self.action_count() * ACTION_F];
        let rows = actions.as_chunks_mut::<ACTION_F>().0.iter_mut();
        let heads = self.heads.as_chunks::<ACTION_HEAD>().0;
        for ((out, head), cards) in rows.zip(heads).zip(self.action_cards()) {
            let (first, means) = out.split_at_mut(ACTION_HEAD);
            first.copy_from_slice(head);
            for (mean, keys) in means.as_chunks_mut::<CARD_F>().0.iter_mut().zip(cards) {
                for key in keys {
                    key.write(facts, &mut one);
                    mean.iter_mut().zip(&one).for_each(|(m, x)| *m += x);
                }
                if keys.len() > 1 {
                    mean.iter_mut().for_each(|m| *m /= keys.len() as f32);
                }
            }
        }
        let mut lingering = vec![0.0; self.lingering.len() * LINGER_F];
        let rows = lingering.as_chunks_mut::<LINGER_F>().0.iter_mut();
        for (out, (head, cards)) in rows.zip(&self.lingering) {
            let (first, rest) = out.split_at_mut(LINGER_HEAD);
            first.copy_from_slice(head);
            for (out, key) in rest.as_chunks_mut::<CARD_F>().0.iter_mut().zip(cards) {
                if let Some(key) = key {
                    key.write(facts, out);
                }
            }
        }
        Encoded {
            card_rows: self.cards.iter().map(|c| c.row).collect(),
            cards,
            globals: self.globals.clone(),
            actions,
            lingering,
            action_rows: self.action_rows.clone(),
        }
    }
}

/// Encodes the decision `view` is about, as the numbers a network trains on.
pub fn encode(view: &PlayerView) -> Encoded {
    decision(view).full(view.shared())
}

/// The decision `view` is about, in short.
pub fn decision(view: &PlayerView) -> Decision {
    let cards = CardEncoder {
        shared: view.shared(),
    };
    let enc = Encoder {
        obs: view.observation(),
        facts: Facts::of(cards.shared),
        cards,
    };
    let mut keys = Vec::with_capacity(96);
    enc.all_cards(&mut keys);
    keys.extend(view.own_deck().into_iter().map(|card| {
        enc.key(
            u32::from(card.0) + 1,
            None,
            None,
            At::Deck,
            Some(true),
            Position::FaceDown,
        )
    }));
    let mut globals = Vec::with_capacity(GLOBAL_F);
    enc.globals(&mut globals);
    debug_assert_eq!(globals.len(), GLOBAL_F);
    let n = view.actions().len();
    let mut d = Decision {
        cards: keys,
        globals,
        lingering: enc.obs.lingering.iter().map(|l| enc.lingering(l)).collect(),
        heads: Vec::with_capacity(n * ACTION_HEAD),
        named: Vec::with_capacity(2 * n),
        ends: Vec::with_capacity(n),
        action_rows: Vec::with_capacity(n * ACTION_ROWS),
    };
    for a in view.actions() {
        enc.action(a, &mut d);
        debug_assert_eq!(d.heads.len(), d.ends.len() * ACTION_HEAD, "{a:?}");
    }
    d
}

/// Encodes a pick for a deck being built (`ygo-deckbuilder`): `picked` are
/// the cards in it so far, `options` the cards that may come next, one
/// action each. The deck reads as the viewer's own Deck does in a game,
/// but there is no phase, no decision and no action kind, which never
/// happens in one. The game vector holds how many cards are picked and the
/// house rules; an action the copies already picked, which also tells
/// apart cards that look the same (the limbs of Exodia).
pub fn encode_pick(shared: &Shared, picked: &[CardId], options: &[CardId]) -> Decision {
    let enc = CardEncoder { shared };
    let facts = Facts::of(shared);
    let key = |&card: &CardId| {
        let row = enc.row(card);
        let (now, race) = facts.printed[row as usize];
        CardKey {
            row,
            now,
            race,
            place: IN_DECK,
            side: 1,
            position: 3,
        }
    };
    let mut globals = vec![0.0; GLOBAL_F - RULES_F];
    globals[OWN_DECK_COUNT] = picked.len() as f32 / 40.0;
    enc.rules(&mut globals);
    debug_assert_eq!(globals.len(), GLOBAL_F);
    let mut heads = vec![0.0; options.len() * ACTION_HEAD];
    for (head, card) in heads
        .as_chunks_mut::<ACTION_HEAD>()
        .0
        .iter_mut()
        .zip(options)
    {
        let copies = picked.iter().filter(|c| *c == card).count();
        head[TARGET_COUNT] = copies as f32 / 5.0;
    }
    Decision {
        cards: picked.iter().map(key).collect(),
        globals,
        lingering: Vec::new(),
        heads,
        // An option is the action's card; it has no target and no cost.
        named: options.iter().map(key).collect(),
        ends: (1..=options.len() as u32).map(|end| [end; 3]).collect(),
        action_rows: options.iter().flat_map(|&c| [enc.row(c), 0, 0]).collect(),
    }
}

struct Encoder<'a> {
    obs: &'a Observation,
    facts: &'a Facts,
    cards: CardEncoder<'a>,
}

/// What needs no game: a card by itself, and the house rules.
struct CardEncoder<'a> {
    shared: &'a Shared,
}

/// Pushes a one-hot block of `width` with `index` set (none if `None`).
fn one_hot(out: &mut Vec<f32>, width: usize, index: Option<usize>) {
    let start = out.len();
    out.resize(start + width, 0.0);
    if let Some(i) = index {
        out[start + i.min(width - 1)] = 1.0;
    }
}

fn position_slot(position: Position) -> usize {
    match position {
        Position::FaceUpAttack => 0,
        Position::FaceUpDefense => 1,
        Position::FaceDownDefense => 2,
        Position::FaceDown => 3,
        Position::FaceUp => 4,
    }
}

fn flag(out: &mut Vec<f32>, on: bool) {
    out.push(if on { 1.0 } else { 0.0 });
}

impl CardEncoder<'_> {
    /// The card row of `card`: its pool index plus 1 (0 if not in the pool).
    fn row(&self, card: CardId) -> u32 {
        let index = self.shared.pool.index_of(card);
        index.map_or(0, |i| u32::from(i.0) + 1)
    }

    /// Pushes the vector of card `s` without what a `CardKey` tells.
    fn unchanging(&self, s: &CardStats, out: &mut Vec<f32>) {
        let start = out.len();
        let index = self.shared.pool.index_of(s.id).expect("a card of the pool");
        let script = self.shared.script(index);
        flag(out, true);
        flag(out, false);
        let kind = [
            CardKind::Normal,
            CardKind::Effect,
            CardKind::Fusion,
            CardKind::Ritual,
            CardKind::Spell,
            CardKind::Trap,
        ]
        .iter()
        .position(|k| *k == s.kind);
        one_hot(out, 6, kind);
        let subtype = [
            SpellTrapType::Normal,
            SpellTrapType::QuickPlay,
            SpellTrapType::Continuous,
            SpellTrapType::Equip,
            SpellTrapType::Field,
            SpellTrapType::Ritual,
            SpellTrapType::Counter,
        ]
        .iter()
        .position(|t| *t == s.subtype);
        one_hot(out, 7, subtype);
        out.extend([
            f32::from(s.level) / 12.0,
            s.atk as f32 / 5000.0,
            s.def as f32 / 5000.0,
            0.0,
            0.0,
        ]);
        let monster = s.is_monster();
        let attribute = s.attribute.as_deref().map(|a| {
            ATTRIBUTES
                .iter()
                .position(|x| *x == a)
                .unwrap_or(ATTRIBUTES.len())
        });
        one_hot(out, ATTRIBUTES.len() + 1, attribute.filter(|_| monster));
        out.resize(start + RACE + RACES.len() + 1, 0.0);
        flag(out, s.flip);
        flag(out, s.token);
        flag(out, s.is_extra_deck());
        flag(out, script.is_some());
        self.script_features(script, out);
        self.text_features(s, out);
        out.resize(start + CARD_F, 0.0);
    }

    /// What the card's script does, as counts and flags.
    fn script_features(&self, script: Option<&ygo_engine::CardScript>, out: &mut Vec<f32>) {
        let effects = script.map_or(&[][..], |s| &s.effects[..]);
        for kind in 0..7 {
            let n = effects
                .iter()
                .filter(|e| {
                    let k = match e.kind {
                        EffectKind::Ignition => 0,
                        EffectKind::Activate => 1,
                        EffectKind::Trigger { .. } => 2,
                        EffectKind::Flip => 3,
                        EffectKind::Quick => 4,
                        EffectKind::Continuous => 5,
                        EffectKind::Procedure => 6,
                    };
                    k == kind
                })
                .count();
            out.push(n.min(3) as f32 / 3.0);
        }
        let speed = effects.iter().map(|e| e.speed).max().unwrap_or(0);
        out.push(f32::from(speed) / 3.0);
        flag(out, effects.iter().any(|e| e.once_per_turn));
        flag(out, effects.iter().any(|e| e.damage_step));
        let any = |f: fn(&ygo_engine::Effect) -> bool| effects.iter().any(f);
        flag(out, any(|e| e.modify.is_some()));
        flag(out, any(|e| e.restrict.is_some()));
        flag(out, any(|e| e.on_attack.is_some()));
        flag(out, any(|e| e.attack_lock.is_some()));
        flag(out, any(|e| e.on_battle_damage.is_some()));
        flag(out, any(|e| e.replace_battle_destruction.is_some()));
        flag(out, any(|e| e.lock_position.is_some()));
        flag(out, any(|e| e.pierce.is_some()));
        flag(out, any(|e| e.negate.is_some()));
        flag(out, any(|e| e.forbid.is_some()));
        flag(out, any(|e| e.race.is_some()));
        flag(out, any(|e| e.spell_immune.is_some()));
        flag(out, any(|e| e.unattackable.is_some()));
        flag(out, any(|e| e.targets.is_some()));
        flag(out, any(|e| e.cost.is_some() || e.cost_choices.is_some()));
        let start = out.len();
        out.resize(start + TAG_SLOTS, 0.0);
        if let Some(script) = script {
            for (i, tag) in Tag::ALL.iter().enumerate().take(TAG_SLOTS) {
                if script.has(*tag) {
                    out[start + i] = 1.0;
                }
            }
        }
    }

    /// What the card does and the cards it names, from its text. A Normal
    /// Monster's text is a story: nothing.
    fn text_features(&self, s: &CardStats, out: &mut Vec<f32>) {
        let start = out.len();
        if s.kind == CardKind::Normal {
            out.resize(start + TEXT_F, 0.0);
            return;
        }
        meaning::push(&s.text, out);
        let named: Vec<&CardStats> = s.names.iter().map(|&n| self.shared.pool.get(n)).collect();
        let monsters: Vec<&&CardStats> = named.iter().filter(|c| c.is_monster()).collect();
        let mean = |f: fn(&CardStats) -> f32| {
            monsters.iter().map(|c| f(c)).sum::<f32>() / monsters.len().max(1) as f32
        };
        out.push(named.len().min(5) as f32 / 5.0);
        flag(out, !monsters.is_empty());
        flag(out, monsters.len() < named.len());
        flag(out, named.iter().any(|c| c.is_extra_deck()));
        out.extend([
            mean(|c| f32::from(c.level) / 12.0),
            mean(|c| c.atk as f32 / 5000.0),
            mean(|c| c.def as f32 / 5000.0),
        ]);
        debug_assert_eq!(out.len() - start, TEXT_F);
    }

    /// The house rules (`rules.toml`), so one network can play under any.
    fn rules(&self, out: &mut Vec<f32>) {
        let r = &self.shared.rules;
        out.extend([
            r.deck.main_min as f32 / 60.0,
            r.deck.main_max as f32 / 60.0,
            r.deck.extra_max as f32 / 15.0,
            r.deck.default_copy_limit as f32 / 3.0,
            r.field.monster_zones as f32 / 5.0,
            r.field.spell_trap_zones as f32 / 5.0,
            r.field.field_spells_on_field as f32 / 2.0,
            r.hand.opening_size as f32 / 10.0,
            r.hand.max_size as f32 / 10.0,
            r.life.starting_lp as f32 / 8000.0,
            r.summon.normal_or_tribute_per_turn as f32 / 5.0,
            r.summon.tributes_level_5_6 as f32 / 3.0,
            r.summon.tributes_level_7_plus as f32 / 3.0,
            r.summon.max_monsters_entering_per_turn as f32 / 5.0,
        ]);
        flag(out, r.hand.hand_limit_check == HandLimitCheck::AfterDraw);
        for on in [
            r.turn.first_player_skips_draw,
            r.turn.second_player_skips_draw,
            r.turn.first_player_can_attack,
            r.turn.trap_activation_turn_set,
            r.turn.spell_target_monster_set_this_turn,
            r.summon.summon_in_main_phase_2,
            r.summon.flip_summon_counts_toward_limit,
            r.summon.special_summon_counts_toward_limit,
            r.summon.fusion_summons,
            r.summon.ritual_summons,
        ] {
            flag(out, on);
        }
    }
}

impl Encoder<'_> {
    /// Every card the viewer knows of: both sides' hands, zones,
    /// Graveyards, banished cards and Extra Decks, then the cards shown for
    /// a choice and the chain.
    fn all_cards(&self, out: &mut Vec<CardKey>) {
        let viewer = self.obs.viewer;
        for p in [viewer, viewer.opponent()] {
            let side = &self.obs.sides[p.index()];
            let mine = Some(p == viewer);
            let piles: [(&[VisibleCard], Place); 4] = [
                (&side.hand, Place::Hand),
                (&side.graveyard, Place::Graveyard),
                (&side.banished, Place::Banished),
                (&side.extra, Place::Extra),
            ];
            for (pile, place) in piles {
                for c in pile {
                    out.push(self.card(c, place, mine));
                }
            }
            for (i, c) in side.monster_zones.iter().enumerate() {
                if let Some(c) = c {
                    out.push(self.card(c, Place::Monster(i), mine));
                }
            }
            for (i, c) in side.spell_trap_zones.iter().enumerate() {
                if let Some(c) = c {
                    out.push(self.card(c, Place::SpellTrap(i), mine));
                }
            }
            if let Some(c) = &side.field_zone {
                out.push(self.card(c, Place::Field, mine));
            }
        }
        for c in &self.obs.revealed {
            out.push(self.card(c, Place::Revealed, None));
        }
        for link in &self.obs.chain {
            out.push(self.link(link));
        }
    }

    fn link(&self, l: &ChainView) -> CardKey {
        self.key(
            self.cards.row(l.card),
            Some(l.instance),
            None,
            At::Seen(Place::Chain),
            Some(l.controller == self.obs.viewer),
            Position::FaceUp,
        )
    }

    fn card(&self, c: &VisibleCard, place: Place, mine: Option<bool>) -> CardKey {
        match c {
            VisibleCard::Known {
                instance,
                card,
                position,
                stats,
            } => self.key(
                self.cards.row(*card),
                Some(*instance),
                *stats,
                At::Seen(place),
                mine,
                *position,
            ),
            VisibleCard::Hidden { position, .. } => {
                self.key(0, None, None, At::Seen(place), mine, *position)
            }
        }
    }

    /// The key of the card of row `row`. `current` is its ATK and DEF where
    /// an effect may have changed them.
    fn key(
        &self,
        row: u32,
        instance: Option<InstanceId>,
        current: Option<(i32, i32)>,
        place: At,
        mine: Option<bool>,
        position: Position,
    ) -> CardKey {
        let (printed, race) = self.facts.printed[row as usize];
        // The current Type, when an effect changed it (DNA Surgery).
        let changed = instance.and_then(|i| self.obs.types.iter().find(|t| t.0 == i));
        CardKey {
            row,
            now: current.unwrap_or(printed),
            race: match changed {
                Some((_, name)) if race != NO_RACE => race_slot(name),
                _ => race,
            },
            place: match place {
                At::Seen(Place::Hand) => 0,
                At::Seen(Place::Monster(_)) => 1,
                At::Seen(Place::SpellTrap(_)) => 2,
                At::Seen(Place::Field) => 3,
                At::Seen(Place::Graveyard) => 4,
                At::Seen(Place::Banished) => 5,
                At::Seen(Place::Extra) => 6,
                At::Seen(Place::Revealed) => 7,
                At::Seen(Place::Chain) => 8,
                At::Deck => IN_DECK,
            },
            side: match mine {
                Some(true) => 1,
                Some(false) => 2,
                None => 0,
            },
            position: position_slot(position) as u8,
        }
    }

    fn globals(&self, out: &mut Vec<f32>) {
        let obs = self.obs;
        let viewer = obs.viewer;
        let (me, them) = (obs.me(), obs.opponent());
        out.push(me.lp as f32 / 8000.0);
        out.push(them.lp as f32 / 8000.0);
        out.push(obs.turn as f32 / 50.0);
        flag(out, obs.turn_player == viewer);
        let phase = match obs.phase {
            Phase::Draw => 0,
            Phase::Standby => 1,
            Phase::Main1 => 2,
            Phase::Battle(BattleStep::Start) => 3,
            Phase::Battle(BattleStep::Battle) => 4,
            Phase::Battle(BattleStep::Damage) => 5,
            Phase::Battle(BattleStep::End) => 6,
            Phase::Main2 => 7,
            Phase::End => 8,
        };
        one_hot(out, 9, Some(phase));
        let decision = obs.decision.map(|d| match d.kind {
            DecisionKind::HandLimit => 0,
            DecisionKind::MainPhase => 1,
            DecisionKind::BattlePhase => 2,
            DecisionKind::Choose => 3,
            DecisionKind::Respond => 4,
            DecisionKind::Triggers => 5,
            DecisionKind::Replay => 6,
        });
        one_hot(out, 7, decision);
        let window = match obs.window.map(|w| w.0) {
            None => 0,
            Some(WindowKind::Open) => 1,
            Some(WindowKind::SummonDeclared) => 2,
            Some(WindowKind::SummonSuccess) => 3,
            Some(WindowKind::AttackDeclared) => 4,
            Some(WindowKind::DamageCalculation) => 5,
            Some(WindowKind::AfterBattle) => 6,
            Some(WindowKind::Chain) => 7,
            Some(WindowKind::AfterChain) => 8,
        };
        one_hot(out, 9, Some(window));
        flag(out, obs.window.is_some_and(|w| w.1 == viewer));
        for side in [me, them] {
            let monsters = side.monster_zones.iter().flatten().count();
            let spells = side.spell_trap_zones.iter().flatten().count();
            out.extend([
                side.hand.len() as f32 / 10.0,
                side.deck_count as f32 / 40.0,
                side.extra_count as f32 / 15.0,
                side.graveyard.len() as f32 / 20.0,
                side.banished.len() as f32 / 20.0,
                monsters as f32 / 5.0,
                spells as f32 / 5.0,
                if side.field_zone.is_some() { 1.0 } else { 0.0 },
            ]);
        }
        out.push(obs.chain.len() as f32 / 5.0);
        flag(
            out,
            obs.chain.last().is_some_and(|l| l.controller == viewer),
        );
        out.push(obs.question.len() as f32 / OPTION_SLOTS as f32);
        out.push(obs.revealed.len() as f32 / 10.0);
        flag(out, obs.pending_summon.is_some());
        out.push(obs.lingering.len() as f32 / 10.0);
        self.cards.rules(out);
    }

    /// One lingering effect: its kind, the player and card it names, its
    /// numbers, and its source. Exhaustive on purpose: a new kind needs a
    /// slot here.
    fn lingering(&self, l: &Lingering) -> ([f32; LINGER_HEAD], [Option<CardKey>; LINGER_CARDS]) {
        use LingeringKind as K;
        // (slot, the card it names, the player it names, ATK, DEF, a count)
        let (slot, card, player, atk, def, count) = match l.kind {
            K::ReturnControl { card, to } => (0, Some(card), Some(to), 0, 0, 0),
            K::Stats { card, atk, def } => (1, Some(card), None, atk, def, 0),
            K::Destroy { card } => (2, Some(card), None, 0, 0, 0),
            K::CannotAttack { card } => (3, Some(card), None, 0, 0, 0),
            K::DamageCalcStats { card, atk, def } => (4, Some(card), None, atk, def, 0),
            K::Marked { card } => (5, Some(card), None, 0, 0, 0),
            K::BattleShield { player } => (6, None, Some(player), 0, 0, 0),
            K::PositionLocked { card } => (7, Some(card), None, 0, 0, 0),
            K::NoSpellsOrTraps => (8, None, None, 0, 0, 0),
            K::Negated { card } => (9, Some(card), None, 0, 0, 0),
            K::ZoneLocked { player, zone } => (10, None, Some(player), 0, 0, zone),
            K::ReturnToHand {
                card,
                player,
                standbys,
            } => (11, Some(card), Some(player), 0, 0, standbys),
            K::ReturnToField {
                card, player, zone, ..
            } => (12, Some(card), Some(player), 0, 0, zone),
            K::Borrowed { card, player } => (13, Some(card), Some(player), 0, 0, 0),
            K::HatMonster { card } => (14, Some(card), None, 0, 0, 0),
            K::Race { card } => (15, Some(card), None, 0, 0, 0),
            K::StatChangesReversed => (16, None, None, 0, 0, 0),
            K::MustTribute { player, card } => (17, Some(card), Some(player), 0, 0, 0),
            K::NoBattlePhase { player } => (18, None, Some(player), 0, 0, 0),
            K::NoSummons { player } => (19, None, Some(player), 0, 0, 0),
        };
        let mut head = Vec::with_capacity(LINGER_HEAD);
        let out = &mut head;
        one_hot(out, LINGER_SLOTS, Some(slot));
        let viewer = self.obs.viewer;
        flag(out, player == Some(viewer));
        flag(out, player == Some(viewer.opponent()));
        flag(out, player.is_none());
        out.extend([
            atk as f32 / 5000.0,
            def as f32 / 5000.0,
            l.expires_turn.saturating_sub(self.obs.turn).min(8) as f32 / 4.0,
            f32::from(count) / 5.0,
        ]);
        let head = head.try_into().expect("a lingering effect's head");
        (
            head,
            [
                Some(self.instance(l.source)),
                card.map(|c| self.instance(c)),
            ],
        )
    }

    /// The key of instance `id` as the viewer sees it; a hidden card's if
    /// they cannot see it.
    fn instance(&self, id: InstanceId) -> CardKey {
        if let Some(f) = self.obs.find(id) {
            self.card(f.card, f.place, f.owner.map(|o| o == self.obs.viewer))
        } else if let Some(link) = self.obs.chain.iter().find(|l| l.instance == id) {
            self.link(link)
        } else {
            self.key(
                0,
                None,
                None,
                At::Seen(Place::Revealed),
                None,
                Position::FaceDown,
            )
        }
    }

    fn action(&self, a: &Action, d: &mut Decision) {
        let out = &mut d.heads;
        let kind = match a {
            Action::Discard { .. } => 0,
            Action::Summon { .. } => 1,
            Action::FlipSummon { .. } => 2,
            Action::ChangePosition { .. } => 3,
            Action::SetSpellTrap { .. } => 4,
            Action::Activate { .. } => 5,
            Action::ProcedureSummon { .. } => 6,
            Action::Choose { .. } | Action::Declare { .. } => 7,
            Action::Answer { .. } => 8,
            Action::Pass => 9,
            Action::EnterBattlePhase => 10,
            Action::Attack { .. } => 11,
            Action::EndBattlePhase => 12,
            Action::EndTurn => 13,
        };
        one_hot(out, 14, Some(kind));
        let none: &[InstanceId] = &[];
        let (card, targets, costs, face_down, position, effect, option, direct) = match a {
            Action::Discard { card }
            | Action::FlipSummon { card }
            | Action::ChangePosition { card }
            | Action::SetSpellTrap { card }
            | Action::Choose { card } => (Some(*card), none, none, false, None, 0, None, false),
            Action::Summon {
                card,
                tributes,
                face_down,
            } => (
                Some(*card),
                none,
                &tributes[..],
                *face_down,
                None,
                0,
                None,
                false,
            ),
            Action::Activate {
                card,
                effect,
                targets,
                cost,
            } => (
                Some(*card),
                &targets[..],
                &cost[..],
                false,
                None,
                *effect,
                None,
                false,
            ),
            Action::ProcedureSummon {
                card,
                effect,
                cost,
                position,
            } => (
                Some(*card),
                none,
                &cost[..],
                false,
                Some(*position),
                *effect,
                None,
                false,
            ),
            Action::Answer { option } => (None, none, none, false, None, 0, Some(*option), false),
            Action::Attack { attacker, target } => (
                Some(*attacker),
                target.as_slice(),
                none,
                false,
                None,
                0,
                None,
                target.is_none(),
            ),
            // A declared card has no instance: its vector is written below.
            Action::Declare { .. }
            | Action::Pass
            | Action::EnterBattlePhase
            | Action::EndBattlePhase
            | Action::EndTurn => (None, none, none, false, None, 0, None, false),
        };
        flag(out, face_down);
        one_hot(out, 5, position.map(position_slot));
        out.push(f32::from(effect) / 8.0);
        one_hot(out, OPTION_SLOTS, option.map(usize::from));
        out.extend([
            targets.len() as f32 / 5.0,
            if matches!(a, Action::Summon { .. }) {
                0.0
            } else {
                costs.len() as f32 / 5.0
            },
            if matches!(a, Action::Summon { .. }) {
                costs.len() as f32 / 3.0
            } else {
                0.0
            },
        ]);
        flag(out, direct);
        let start = d.named.len();
        match (card, a) {
            (Some(c), _) => d.named.push(self.instance(c)),
            // As a card to pick for a deck: known by name only.
            (None, Action::Declare { card }) => {
                let row = self.cards.row(*card);
                d.named
                    .push(self.key(row, None, None, At::Deck, None, Position::FaceDown));
            }
            (None, _) => {}
        }
        let mut ends = [d.named.len(); ACTION_CARDS];
        d.named.extend(targets.iter().map(|&c| self.instance(c)));
        ends[1] = d.named.len();
        d.named.extend(costs.iter().map(|&c| self.instance(c)));
        ends[2] = d.named.len();
        d.ends.push(ends.map(|end| end as u32));
        // The rows of its card, its first target and its first cost.
        let mut from = start;
        d.action_rows.extend(ends.map(|end| {
            let row = d.named[from..end].first().map_or(0, |c| c.row);
            from = end;
            row
        }));
    }
}
