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

use ygo_data::{CardId, CardKind, HandLimitCheck};
use ygo_engine::{
    Action, BattleStep, CardStats, DecisionKind, EffectKind, InstanceId, Lingering, LingeringKind,
    Observation, Phase, Place, PlayerView, Position, Shared, SpellTrapType, Tag, VisibleCard,
    WindowKind,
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

/// Numbers per legal action.
pub const ACTION_F: usize = 14 // kind
    + 1 // face-down
    + 5 // position
    + 1 // effect number
    + OPTION_SLOTS
    + 4 // targets, costs, tributes, a direct attack
    + ACTION_CARDS * CARD_F; // the card, its targets (mean), its costs or tributes (mean)

/// Rows of a network's card table: row 0 is "unknown or none", card rows
/// follow (index in the pool plus 1); the rest stay unused.
pub const CARD_ROWS: usize = 1024;

/// Card rows per action: its card, its first target, its first cost.
pub const ACTION_ROWS: usize = 3;

/// Numbers per lingering effect.
pub const LINGER_F: usize = LINGER_SLOTS
    + 3 // the player it names: the viewer, the opponent, none
    + 2 // ATK and DEF change
    + 2 // turns left, a count (a zone, Standby Phases)
    + LINGER_CARDS * CARD_F; // its source, the card it names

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

/// Encodes the decision `view` is about.
pub fn encode(view: &PlayerView) -> Encoded {
    let enc = Encoder {
        obs: view.observation(),
        cards: CardEncoder {
            shared: view.shared(),
        },
    };
    let mut cards = Vec::new();
    enc.all_cards(&mut cards);
    let mut card_rows = Vec::with_capacity(cards.len() / CARD_F + 40);
    enc.all_rows(&mut card_rows);
    for id in view.own_deck() {
        card_rows.push(enc.cards.row(id));
        let start = cards.len();
        enc.known(
            id,
            None,
            None,
            At::Deck,
            Some(true),
            Position::FaceDown,
            &mut cards,
        );
        debug_assert_eq!(cards.len() - start, CARD_F);
    }
    let mut globals = Vec::with_capacity(GLOBAL_F);
    enc.globals(&mut globals);
    debug_assert_eq!(globals.len(), GLOBAL_F);
    let mut actions = Vec::with_capacity(view.actions().len() * ACTION_F);
    let mut action_rows = Vec::with_capacity(view.actions().len() * ACTION_ROWS);
    for a in view.actions() {
        let start = actions.len();
        enc.action(a, &mut actions, &mut action_rows);
        debug_assert_eq!(actions.len() - start, ACTION_F, "{a:?}");
    }
    let lingering_effects = &view.observation().lingering;
    let mut lingering = Vec::with_capacity(lingering_effects.len() * LINGER_F);
    for l in lingering_effects {
        let start = lingering.len();
        enc.lingering(l, &mut lingering);
        debug_assert_eq!(lingering.len() - start, LINGER_F, "{l:?}");
    }
    debug_assert_eq!(card_rows.len() * CARD_F, cards.len());
    Encoded {
        cards,
        globals,
        actions,
        lingering,
        card_rows,
        action_rows,
    }
}

/// Encodes a pick for a deck being built (`ygo-deckbuilder`): `picked` are
/// the cards in it so far, `options` the cards that may come next, one
/// action each. The deck reads as the viewer's own Deck does in a game,
/// but there is no phase, no decision and no action kind, which never
/// happens in one. The game vector holds how many cards are picked and the
/// house rules; an action the copies already picked, which also tells
/// apart cards that look the same (the limbs of Exodia).
pub fn encode_pick(shared: &Shared, picked: &[CardId], options: &[CardId]) -> Encoded {
    let enc = CardEncoder { shared };
    let vector = |card: CardId, out: &mut Vec<f32>| {
        enc.known(
            card,
            None,
            None,
            At::Deck,
            Some(true),
            Position::FaceDown,
            out,
        );
    };
    let card_rows = picked.iter().map(|&c| enc.row(c)).collect();
    // An option is the action's card; it has no target and no cost.
    let action_rows = options.iter().flat_map(|&c| [enc.row(c), 0, 0]).collect();
    let mut cards = Vec::with_capacity(picked.len() * CARD_F);
    for &card in picked {
        vector(card, &mut cards);
    }
    let mut globals = vec![0.0; GLOBAL_F - RULES_F];
    globals[OWN_DECK_COUNT] = picked.len() as f32 / 40.0;
    enc.rules(&mut globals);
    debug_assert_eq!(globals.len(), GLOBAL_F);
    let mut actions = Vec::with_capacity(options.len() * ACTION_F);
    for &card in options {
        let start = actions.len();
        actions.resize(start + TARGET_COUNT, 0.0);
        let copies = picked.iter().filter(|&&c| c == card).count();
        actions.push(copies as f32 / 5.0);
        actions.resize(start + ACTION_F - ACTION_CARDS * CARD_F, 0.0);
        vector(card, &mut actions);
        actions.resize(start + ACTION_F, 0.0);
    }
    Encoded {
        cards,
        globals,
        actions,
        lingering: Vec::new(),
        card_rows,
        action_rows,
    }
}

struct Encoder<'a> {
    obs: &'a Observation,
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

fn flag(out: &mut Vec<f32>, on: bool) {
    out.push(if on { 1.0 } else { 0.0 });
}

impl CardEncoder<'_> {
    fn stats(&self, card: CardId) -> Option<(&CardStats, Option<&ygo_engine::CardScript>)> {
        let pool = &self.shared.pool;
        let index = pool.index_of(card)?;
        Some((pool.get(index), self.shared.script(index)))
    }

    /// The card row of `card`: its pool index plus 1 (0 if not in the pool).
    fn row(&self, card: CardId) -> u32 {
        let row = self
            .shared
            .pool
            .index_of(card)
            .map_or(0, |i| u32::from(i.0) + 1);
        assert!((row as usize) < CARD_ROWS, "the card table is too small");
        row
    }

    /// The card vector of a card known by name. `current` is its ATK and
    /// DEF and `race_now` its Type where an effect may have changed them.
    #[allow(clippy::too_many_arguments)]
    fn known(
        &self,
        card: CardId,
        current: Option<(i32, i32)>,
        race_now: Option<&str>,
        place: At,
        mine: Option<bool>,
        position: Position,
        out: &mut Vec<f32>,
    ) {
        let start = out.len();
        let Some((s, script)) = self.stats(card) else {
            // Not in the pool: cannot happen in a game; encode as hidden.
            flag(out, false);
            flag(out, true);
            out.resize(start + CARD_F - PLACE_F, 0.0);
            self.where_and_how(place, mine, position, out);
            return;
        };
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
        let (atk, def) = current.unwrap_or((s.atk, s.def));
        out.extend([
            f32::from(s.level) / 12.0,
            s.atk as f32 / 5000.0,
            s.def as f32 / 5000.0,
            atk as f32 / 5000.0,
            def as f32 / 5000.0,
        ]);
        let monster = s.is_monster();
        let attribute = s.attribute.as_deref().map(|a| {
            ATTRIBUTES
                .iter()
                .position(|x| *x == a)
                .unwrap_or(ATTRIBUTES.len())
        });
        one_hot(out, ATTRIBUTES.len() + 1, attribute.filter(|_| monster));
        let race_now = race_now.unwrap_or(&s.race);
        let race = monster.then(|| {
            RACES
                .iter()
                .position(|r| *r == race_now)
                .unwrap_or(RACES.len())
        });
        one_hot(out, RACES.len() + 1, race);
        flag(out, s.flip);
        flag(out, s.token);
        flag(out, s.is_extra_deck());
        flag(out, script.is_some());
        self.script_features(script, out);
        self.text_features(s, out);
        self.where_and_how(place, mine, position, out);
        debug_assert_eq!(out.len() - start, CARD_F);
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

    /// Place, side and position: the last `PLACE_F` numbers of every card.
    fn where_and_how(&self, place: At, mine: Option<bool>, position: Position, out: &mut Vec<f32>) {
        let p = match place {
            At::Seen(Place::Hand) => 0,
            At::Seen(Place::Monster(_)) => 1,
            At::Seen(Place::SpellTrap(_)) => 2,
            At::Seen(Place::Field) => 3,
            At::Seen(Place::Graveyard) => 4,
            At::Seen(Place::Banished) => 5,
            At::Seen(Place::Extra) => 6,
            At::Seen(Place::Revealed) => 7,
            At::Seen(Place::Chain) => 8,
            At::Deck => 9,
        };
        one_hot(out, 10, Some(p));
        flag(out, mine == Some(true));
        flag(out, mine == Some(false));
        let pos = match position {
            Position::FaceUpAttack => 0,
            Position::FaceUpDefense => 1,
            Position::FaceDownDefense => 2,
            Position::FaceDown => 3,
            Position::FaceUp => 4,
        };
        one_hot(out, 5, Some(pos));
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
    fn visible_row(&self, c: &VisibleCard) -> u32 {
        match c {
            VisibleCard::Known { card, .. } => self.cards.row(*card),
            VisibleCard::Hidden { .. } => 0,
        }
    }

    /// The row of instance `id` as the viewer sees it (as `instance`): 0
    /// when they cannot see it.
    fn instance_row(&self, id: InstanceId) -> u32 {
        if let Some(f) = self.obs.find(id) {
            self.visible_row(f.card)
        } else if let Some(link) = self.obs.chain.iter().find(|l| l.instance == id) {
            self.cards.row(link.card)
        } else {
            0
        }
    }

    /// The card rows of `all_cards`, in the same order.
    fn all_rows(&self, rows: &mut Vec<u32>) {
        let viewer = self.obs.viewer;
        for p in [viewer, viewer.opponent()] {
            let side = &self.obs.sides[p.index()];
            for pile in [&side.hand, &side.graveyard, &side.banished, &side.extra] {
                rows.extend(pile.iter().map(|c| self.visible_row(c)));
            }
            for c in side
                .monster_zones
                .iter()
                .chain(&side.spell_trap_zones)
                .flatten()
            {
                rows.push(self.visible_row(c));
            }
            if let Some(c) = &side.field_zone {
                rows.push(self.visible_row(c));
            }
        }
        rows.extend(self.obs.revealed.iter().map(|c| self.visible_row(c)));
        rows.extend(self.obs.chain.iter().map(|l| self.cards.row(l.card)));
    }

    /// Every card the viewer knows of: both sides' hands, zones,
    /// Graveyards, banished cards and Extra Decks, then the cards shown for
    /// a choice and the chain.
    fn all_cards(&self, out: &mut Vec<f32>) {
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
                    self.card(c, place, mine, out);
                }
            }
            for (i, c) in side.monster_zones.iter().enumerate() {
                if let Some(c) = c {
                    self.card(c, Place::Monster(i), mine, out);
                }
            }
            for (i, c) in side.spell_trap_zones.iter().enumerate() {
                if let Some(c) = c {
                    self.card(c, Place::SpellTrap(i), mine, out);
                }
            }
            if let Some(c) = &side.field_zone {
                self.card(c, Place::Field, mine, out);
            }
        }
        for c in &self.obs.revealed {
            self.card(c, Place::Revealed, None, out);
        }
        for link in &self.obs.chain {
            self.known(
                link.card,
                Some(link.instance),
                None,
                At::Seen(Place::Chain),
                Some(link.controller == viewer),
                Position::FaceUp,
                out,
            );
        }
    }

    fn card(&self, c: &VisibleCard, place: Place, mine: Option<bool>, out: &mut Vec<f32>) {
        match c {
            VisibleCard::Known {
                instance,
                card,
                position,
                stats,
            } => self.known(
                *card,
                Some(*instance),
                *stats,
                At::Seen(place),
                mine,
                *position,
                out,
            ),
            VisibleCard::Hidden { position, .. } => {
                let start = out.len();
                flag(out, false);
                flag(out, true);
                out.resize(start + CARD_F - PLACE_F, 0.0);
                self.cards
                    .where_and_how(At::Seen(place), mine, *position, out);
                debug_assert_eq!(out.len() - start, CARD_F);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn known(
        &self,
        card: CardId,
        instance: Option<InstanceId>,
        current: Option<(i32, i32)>,
        place: At,
        mine: Option<bool>,
        position: Position,
        out: &mut Vec<f32>,
    ) {
        // The current Type, when an effect changed it (DNA Surgery).
        let changed = instance.and_then(|i| self.obs.types.iter().find(|t| t.0 == i));
        let race_now = changed.map(|t| t.1.as_str());
        self.cards
            .known(card, current, race_now, place, mine, position, out);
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
    fn lingering(&self, l: &Lingering, out: &mut Vec<f32>) {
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
        self.instance(l.source, out);
        match card {
            Some(c) => self.instance(c, out),
            None => out.resize(out.len() + CARD_F, 0.0),
        }
    }

    /// The card vector of instance `id` as the viewer sees it; a hidden
    /// vector if they cannot see it.
    fn instance(&self, id: InstanceId, out: &mut Vec<f32>) {
        let viewer = self.obs.viewer;
        if let Some(f) = self.obs.find(id) {
            self.card(f.card, f.place, f.owner.map(|o| o == viewer), out);
        } else if let Some(link) = self.obs.chain.iter().find(|l| l.instance == id) {
            self.known(
                link.card,
                Some(id),
                None,
                At::Seen(Place::Chain),
                Some(link.controller == viewer),
                Position::FaceUp,
                out,
            );
        } else {
            self.card(
                &VisibleCard::Hidden {
                    instance: id,
                    position: Position::FaceDown,
                },
                Place::Revealed,
                None,
                out,
            );
        }
    }

    /// The mean card vector of `ids`; zeros when there are none.
    fn mean(&self, ids: &[InstanceId], out: &mut Vec<f32>) {
        let start = out.len();
        out.resize(start + CARD_F, 0.0);
        if ids.is_empty() {
            return;
        }
        let mut one = Vec::with_capacity(CARD_F);
        for &id in ids {
            one.clear();
            self.instance(id, &mut one);
            for (o, x) in out[start..].iter_mut().zip(&one) {
                *o += x;
            }
        }
        for o in &mut out[start..] {
            *o /= ids.len() as f32;
        }
    }

    fn action(&self, a: &Action, out: &mut Vec<f32>, rows: &mut Vec<u32>) {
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
        let pos = position.map(|p| match p {
            Position::FaceUpAttack => 0,
            Position::FaceUpDefense => 1,
            Position::FaceDownDefense => 2,
            Position::FaceDown => 3,
            Position::FaceUp => 4,
        });
        one_hot(out, 5, pos);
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
        match (card, a) {
            (Some(c), _) => self.instance(c, out),
            // As a card to pick for a deck: known by name only.
            (None, Action::Declare { card }) => {
                self.known(*card, None, None, At::Deck, None, Position::FaceDown, out);
            }
            (None, _) => out.resize(out.len() + CARD_F, 0.0),
        }
        self.mean(targets, out);
        self.mean(costs, out);
        let first = |ids: &[InstanceId]| ids.first().map_or(0, |&i| self.instance_row(i));
        rows.extend([
            match a {
                Action::Declare { card } => self.cards.row(*card),
                _ => card.map_or(0, |c| self.instance_row(c)),
            },
            first(targets),
            first(costs),
        ]);
    }
}
