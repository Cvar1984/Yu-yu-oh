//! The screen for one moment of the game, as JSON for the page. Built only
//! from the human's observation and the public card pool.

use serde::Serialize;
use ygo_data::{CardId, CardKind};
use ygo_engine::{
    Action, BattleStep, CardPool, DecisionKind, Event, InstanceId, Location, Observation, Phase,
    Place, PlayerId, Position, Side, SpellTrapType, VisibleCard, WindowKind,
};
use ygo_play::describe;
use ygo_play::session::PlaySession;

/// How many of the latest log lines the page gets.
const LOG_LINES: usize = 300;

#[derive(Serialize)]
pub struct View {
    turn: u32,
    phase: &'static str,
    your_turn: bool,
    /// What the human is being asked, if anything.
    prompt: Option<&'static str>,
    you: SideView,
    opponent: SideView,
    hand: Vec<CardView>,
    chain: Vec<ChainView>,
    /// The attack being made, if any: who attacks whom (no target: direct).
    attack: Option<AttackView>,
    /// A summon declared and not yet complete (the moment Counter Traps
    /// answer): the monster as the human sees it, and whose it is.
    summon: Option<SummonView>,
    /// The effect waiting for a choice (a card to pick, a question), when
    /// the human is the one choosing.
    choice: Option<ChoiceView>,
    /// The human orders their triggered effects (or declines them).
    triggers: bool,
    /// A response window at a phase step where nothing happened that
    /// could be answered (Standby, Battle start, End Phase): the page may
    /// pass it by itself.
    quiet: bool,
    /// In a response window, the human's cards whose moment this is (a
    /// Mirror Force when a monster attacks): the page asks about these. A
    /// card that could be activated at any time (Waboku) is not listed.
    asks: Vec<u8>,
    actions: Vec<ActionView>,
    /// The latest lines, oldest first, and how many there are in all.
    log: Vec<String>,
    log_total: usize,
    result: Option<String>,
}

#[derive(Serialize)]
struct SideView {
    lp: u32,
    hand: usize,
    deck: usize,
    extra: usize,
    monsters: Vec<Option<CardView>>,
    spells: Vec<Option<CardView>>,
    field: Option<CardView>,
    /// Top card last.
    graveyard: Vec<CardView>,
    banished: Vec<CardView>,
}

#[derive(Serialize)]
struct CardView {
    instance: u8,
    /// The card's id (its password), for its image; `None` when hidden.
    id: Option<u32>,
    /// `None` when the human cannot see the card.
    name: Option<String>,
    /// monster, effect, fusion, ritual, spell, trap, or hidden.
    kind: &'static str,
    /// attack, defense, set (face-down), or up (face-up Spell or Trap,
    /// or a card off the field).
    position: &'static str,
    /// Current ATK/DEF on the field, printed values elsewhere.
    atk: Option<i32>,
    def: Option<i32>,
    level: Option<u8>,
    /// Attribute and type for monsters, subtype for Spells and Traps.
    detail: Option<String>,
}

#[derive(Serialize)]
struct ChainView {
    name: String,
    yours: bool,
    /// The card that started the link (activations are public).
    instance: u8,
    id: u32,
}

#[derive(Serialize)]
struct ChoiceView {
    /// The card whose effect asks (it is resolving, so it is public).
    instance: u8,
    id: u32,
    name: String,
    /// Its text, to read what the choice is for.
    text: Option<String>,
    /// Whether it is the human's own effect (no: the opponent's effect
    /// asks the human, as Painful Choice does).
    yours: bool,
    /// The names of its targets, as the human sees them.
    targets: Vec<String>,
    /// Where the cards to pick are: "your Deck", "your opponent's hand",
    /// "the field"; `None` for a question or a mixed set.
    from: Option<&'static str>,
    /// The card a question is about (the monster a position question
    /// places).
    about: Option<CardView>,
}

#[derive(Serialize)]
struct SummonView {
    card: CardView,
    yours: bool,
}

#[derive(Serialize)]
struct AttackView {
    attacker: u8,
    target: Option<u8>,
    yours: bool,
}

#[derive(Serialize)]
struct ActionView {
    index: usize,
    text: String,
    /// The card it is about (the attacker for an attack), to offer it when
    /// that card is picked.
    card: Option<u8>,
    /// The cards it aims at: an attack's target, an activation's targets.
    /// Empty for a direct attack.
    targets: Vec<u8>,
    /// The cards that pay for it: Tributes, a discard.
    costs: Vec<u8>,
    kind: &'static str,
    /// `card` as the human sees it, wherever it is (a Deck search's
    /// options too); hidden cards stay hidden.
    subject: Option<CardView>,
    /// Where a card to choose is ("your Deck", "the field").
    place: Option<&'static str>,
    /// Which of the card's effects an activation uses.
    effect: Option<u8>,
}

/// Something the page animates and sounds: what happened, to which card
/// (instance ids reveal nothing about a hidden card) and to whom. Card ids
/// and names never appear here; the page reads them from the step's view.
#[derive(Serialize, Debug, PartialEq)]
pub struct Cue {
    /// turn, battle, draw, summon, special, fusion, ritual, flip, set,
    /// activate, attack, damage, pay, gain, destroy, graveyard, banish,
    /// to_hand, to_deck, negate, control, equip, coin, shuffle, game_over.
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<u8>,
    /// An attack's target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<u8>,
    /// Whether it happens to the human (or is done by them), when the
    /// event names a player.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yours: Option<bool>,
    /// Life Points for damage, payments and gains; 1 for heads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<u32>,
}

/// The cues for the events of one move, in order, as `viewer` may see them.
pub fn cues(events: &[Event], viewer: PlayerId) -> Vec<Cue> {
    let cue = |kind, card: Option<InstanceId>, yours: Option<PlayerId>| Cue {
        kind,
        card: card.map(|c| c.0),
        target: None,
        yours: yours.map(|p| p == viewer),
        amount: None,
    };
    events
        .iter()
        .filter_map(|e| {
            Some(match *e {
                Event::TurnStarted { player, .. } => cue("turn", None, Some(player)),
                Event::PhaseEntered {
                    phase: Phase::Battle(BattleStep::Start),
                } => cue("battle", None, None),
                Event::Drew { player, card } => cue("draw", Some(card), Some(player)),
                Event::Summoned {
                    player,
                    card,
                    position,
                } => cue(
                    if position.is_face_up() {
                        "summon"
                    } else {
                        "set"
                    },
                    Some(card),
                    Some(player),
                ),
                Event::SpecialSummoned { player, card, .. } => {
                    cue("special", Some(card), Some(player))
                }
                Event::ReturnedToField { card } => cue("special", Some(card), None),
                Event::FusionSummoned { player, card, .. } => {
                    cue("fusion", Some(card), Some(player))
                }
                Event::RitualSummoned { player, card, .. } => {
                    cue("ritual", Some(card), Some(player))
                }
                Event::FlipSummoned { player, card } => cue("flip", Some(card), Some(player)),
                Event::Flipped { card } => cue("flip", Some(card), None),
                Event::SetCard { player, card } => cue("set", Some(card), Some(player)),
                Event::Activated {
                    card, controller, ..
                } => cue("activate", Some(card), Some(controller)),
                Event::AttackDeclared { attacker, target } => Cue {
                    target: target.map(|t| t.0),
                    ..cue("attack", Some(attacker), None)
                },
                Event::AttackRetargeted { attacker, target } => Cue {
                    target: Some(target.0),
                    ..cue("attack", Some(attacker), None)
                },
                Event::DamageTaken { player, amount, .. } => Cue {
                    amount: Some(amount),
                    ..cue("damage", None, Some(player))
                },
                Event::LifePointsPaid { player, amount, .. } => Cue {
                    amount: Some(amount),
                    ..cue("pay", None, Some(player))
                },
                Event::LifePointsGained { player, amount, .. } => Cue {
                    amount: Some(amount),
                    ..cue("gain", None, Some(player))
                },
                Event::DestroyedByBattle { card } | Event::DestroyedByEffect { card, .. } => {
                    cue("destroy", Some(card), None)
                }
                Event::SentToGraveyard { card, .. } => cue("graveyard", Some(card), None),
                Event::Discarded { player, card } | Event::Tributed { player, card } => {
                    cue("graveyard", Some(card), Some(player))
                }
                Event::Banished { card, .. } | Event::TokenRemoved { card } => {
                    cue("banish", Some(card), None)
                }
                Event::AddedToHand { player, card, .. } => cue("to_hand", Some(card), Some(player)),
                Event::ReturnedToDeck { player, card }
                | Event::PlacedOnTopOfDeck { player, card }
                | Event::ReturnedToExtraDeck { player, card } => {
                    cue("to_deck", Some(card), Some(player))
                }
                Event::SummonNegated { card, .. }
                | Event::ActivationNegated { card, .. }
                | Event::EffectNegated { card } => cue("negate", Some(card), None),
                Event::ControlChanged { card, to } => cue("control", Some(card), Some(to)),
                Event::Equipped { card, to } => Cue {
                    target: Some(to.0),
                    ..cue("equip", Some(card), None)
                },
                Event::CoinTossed { player, heads } => Cue {
                    amount: Some(u32::from(heads)),
                    ..cue("coin", None, Some(player))
                },
                Event::DeckShuffled { player } => cue("shuffle", None, Some(player)),
                Event::GameOver { .. } => cue("game_over", None, None),
                _ => return None,
            })
        })
        .collect()
}

/// `c` as the page draws it. Off the field a card has no position: however
/// it lay before, it is shown upright.
fn card_view(obs: &Observation, pool: &CardPool, c: &VisibleCard, on_field: bool) -> CardView {
    let position = match c.position() {
        _ if !on_field => "up",
        Position::FaceUpAttack => "attack",
        Position::FaceUpDefense => "defense",
        Position::FaceDownDefense | Position::FaceDown => "set",
        Position::FaceUp => "up",
    };
    let instance = c.instance().0;
    let VisibleCard::Known { card, stats, .. } = c else {
        return CardView {
            instance,
            id: None,
            name: None,
            kind: "hidden",
            position,
            atk: None,
            def: None,
            level: None,
            detail: None,
        };
    };
    let Some(s) = pool.index_of(*card).map(|i| pool.get(i)) else {
        return CardView {
            instance,
            id: None,
            name: None,
            kind: "hidden",
            position,
            atk: None,
            def: None,
            level: None,
            detail: None,
        };
    };
    let monster = s.is_monster();
    // Its Type now, when an effect changed it (DNA Surgery).
    let race = obs
        .types
        .iter()
        .find(|t| t.0.0 == instance)
        .map_or(&s.race, |t| &t.1);
    let (atk, def) = match stats {
        Some((a, d)) => (Some(*a), Some(*d)),
        None if monster => (Some(s.atk), Some(s.def)),
        None => (None, None),
    };
    let kind = match s.kind {
        CardKind::Normal => "monster",
        CardKind::Effect => "effect",
        CardKind::Fusion => "fusion",
        CardKind::Ritual => "ritual",
        CardKind::Spell => "spell",
        CardKind::Trap => "trap",
    };
    let detail = if monster {
        Some(
            format!("{} {race}", s.attribute.as_deref().unwrap_or(""))
                .trim()
                .to_string(),
        )
    } else {
        Some(
            match s.subtype {
                SpellTrapType::QuickPlay => "Quick-Play",
                SpellTrapType::Continuous => "Continuous",
                SpellTrapType::Equip => "Equip",
                SpellTrapType::Field => "Field",
                SpellTrapType::Ritual => "Ritual",
                SpellTrapType::Counter => "Counter",
                SpellTrapType::Normal | SpellTrapType::None => "Normal",
            }
            .to_string(),
        )
    };
    CardView {
        instance,
        id: Some(card.0),
        name: Some(s.name.clone()),
        kind,
        position,
        atk,
        def,
        level: monster.then_some(s.level),
        detail,
    }
}

fn side_view(obs: &Observation, pool: &CardPool, side: &Side) -> SideView {
    let zone = |z: &Option<VisibleCard>| z.as_ref().map(|c| card_view(obs, pool, c, true));
    let pile = |p: &[VisibleCard]| p.iter().map(|c| card_view(obs, pool, c, false)).collect();
    SideView {
        lp: side.lp,
        hand: side.hand.len(),
        deck: side.deck_count,
        extra: side.extra_count,
        monsters: side.monster_zones.iter().map(zone).collect(),
        spells: side.spell_trap_zones.iter().map(zone).collect(),
        field: zone(&side.field_zone),
        graveyard: pile(&side.graveyard),
        banished: pile(&side.banished),
    }
}

fn action_kind(a: &Action) -> &'static str {
    match a {
        Action::Discard { .. } => "discard",
        Action::Summon {
            face_down: true, ..
        } => "set",
        Action::Summon { .. } => "summon",
        Action::ProcedureSummon { .. } => "summon",
        Action::FlipSummon { .. } => "flip",
        Action::ChangePosition { .. } => "position",
        Action::SetSpellTrap { .. } => "set",
        Action::Activate { .. } => "activate",
        Action::Choose { .. } => "choose",
        Action::Declare { .. } => "declare",
        Action::Answer { .. } => "answer",
        Action::Pass => "pass",
        Action::EnterBattlePhase => "battle",
        Action::Attack { .. } => "attack",
        Action::EndBattlePhase => "end_battle",
        Action::EndTurn => "end_turn",
    }
}

fn prompt(obs: &Observation, declares: bool) -> Option<&'static str> {
    let d = obs.decision.filter(|d| d.player == obs.viewer)?;
    Some(match d.kind {
        DecisionKind::HandLimit => "Too many cards: choose one to send to the Graveyard",
        DecisionKind::MainPhase => "Your move",
        DecisionKind::BattlePhase => "Battle: attack or end the Battle Phase",
        DecisionKind::Choose if !obs.question.is_empty() => "Choose an option",
        DecisionKind::Choose if declares => "Declare a card name",
        DecisionKind::Choose => "Choose a card",
        DecisionKind::Respond => "Respond, or pass",
        DecisionKind::Triggers => "Choose which effect goes on the chain first",
        DecisionKind::Replay => "The attack target is gone: attack again or stop",
    })
}

/// Where a card is, said from the human's side: the decider knows where
/// they choose from (the card text says so), even for cards revealed only
/// to them.
fn place_of(session: &PlaySession, obs: &Observation, card: InstanceId) -> Option<&'static str> {
    let inst = session.game().instance(card);
    let mine = inst.owner == obs.viewer;
    Some(match inst.location {
        Location::Deck if mine => "your Deck",
        Location::Deck => "your opponent's Deck",
        Location::Hand if mine => "your hand",
        Location::Hand => "your opponent's hand",
        Location::Graveyard if mine => "your Graveyard",
        Location::Graveyard => "your opponent's Graveyard",
        Location::Banished => "the banished cards",
        Location::Extra if mine => "your Extra Deck",
        Location::Extra => "your opponent's Extra Deck",
        Location::MonsterZone(_) | Location::SpellTrapZone(_) | Location::FieldZone => "the field",
        Location::Gone => return None,
    })
}

/// The one place all the cards a choice offers are in, if there is one.
fn choice_from(session: &PlaySession, obs: &Observation) -> Option<&'static str> {
    let mut places = session.actions().iter().filter_map(|a| match a {
        Action::Choose { card } => place_of(session, obs, *card),
        _ => None,
    });
    let first = places.next()?;
    places.all(|p| p == first).then_some(first)
}

fn on_field(place: Place) -> bool {
    matches!(
        place,
        Place::Monster(_) | Place::SpellTrap(_) | Place::Field
    )
}

/// A card known by name alone (one to declare); it is no card of the game.
fn named(obs: &Observation, pool: &CardPool, card: CardId) -> CardView {
    let known = VisibleCard::Known {
        instance: InstanceId(u8::MAX),
        card,
        position: Position::FaceUp,
        stats: None,
    };
    card_view(obs, pool, &known, false)
}

/// Whether the human is asked to respond at a bare phase step: an open
/// window, no chain, no attack, and nothing in it but the turn and phase
/// moving on (and draws).
fn quiet_window(session: &PlaySession, obs: &Observation) -> bool {
    let responding = obs
        .decision
        .is_some_and(|d| d.player == obs.viewer && d.kind == DecisionKind::Respond);
    let Some((kind, events)) = session.game().window() else {
        return false;
    };
    responding
        && kind == WindowKind::Open
        && obs.chain.is_empty()
        && obs.attack.is_none()
        && events.iter().all(|e| {
            matches!(
                e,
                Event::PhaseEntered { .. }
                    | Event::TurnStarted { .. }
                    | Event::Drew { .. }
                    | Event::DeckShuffled { .. }
            )
        })
}

/// The human's cards that answer what just happened, in a response window.
fn asks(session: &PlaySession, obs: &Observation) -> Vec<u8> {
    if !obs
        .decision
        .is_some_and(|d| d.player == obs.viewer && d.kind == DecisionKind::Respond)
    {
        return Vec::new();
    }
    let mut cards: Vec<u8> = session
        .actions()
        .iter()
        .filter_map(|a| match a {
            Action::Activate { card, effect, .. } => Some((*card, *effect)),
            _ => None,
        })
        .filter(|&(card, effect)| session.game().answers_the_moment(card, effect))
        .map(|(card, _)| card.0)
        .collect();
    cards.dedup();
    cards
}

fn choice(session: &PlaySession, obs: &Observation) -> Option<ChoiceView> {
    let decision = obs.decision.filter(|d| d.player == obs.viewer)?;
    if decision.kind != DecisionKind::Choose {
        return None;
    }
    let link = obs.resolving.as_ref()?;
    let pool = &session.game().shared().pool;
    let name_of = |i: InstanceId| match obs.find(i).map(|f| f.card) {
        Some(VisibleCard::Known { card, .. }) => describe::card_name(pool, *card).to_string(),
        _ => "a face-down card".to_string(),
    };
    Some(ChoiceView {
        instance: link.instance.0,
        id: link.card.0,
        name: describe::card_name(pool, link.card).to_string(),
        text: session.card_text(link.instance),
        yours: link.controller == obs.viewer,
        targets: link.targets.iter().map(|&t| name_of(t)).collect(),
        from: choice_from(session, obs),
        about: obs
            .asked_about
            .as_ref()
            .map(|c| card_view(obs, pool, c, false)),
    })
}

/// The screen now; `with_log: false` leaves the log lines out (an
/// animation step: the page takes them from the final view).
pub fn build(session: &PlaySession, with_log: bool) -> View {
    let obs = session.observation();
    let pool = &session.game().shared().pool;
    let texts = session.action_texts();
    let actions = session
        .actions()
        .iter()
        .zip(texts)
        .enumerate()
        .map(|(index, (a, text))| ActionView {
            index,
            text,
            card: PlaySession::subject(a).map(|i| i.0),
            targets: match a {
                Action::Attack {
                    target: Some(t), ..
                } => vec![t.0],
                Action::Activate { targets, .. } => targets.iter().map(|t| t.0).collect(),
                _ => Vec::new(),
            },
            kind: action_kind(a),
            subject: PlaySession::subject(a)
                .and_then(|i| obs.find(i))
                .map(|f| card_view(&obs, pool, f.card, on_field(f.place)))
                .or_else(|| match a {
                    Action::Declare { card } => Some(named(&obs, pool, *card)),
                    _ => None,
                }),
            costs: match a {
                Action::Activate { cost, .. } | Action::ProcedureSummon { cost, .. } => {
                    cost.iter().map(|c| c.0).collect()
                }
                Action::Summon { tributes, .. } => tributes.iter().map(|c| c.0).collect(),
                _ => Vec::new(),
            },
            place: match a {
                Action::Choose { card } => place_of(session, &obs, *card),
                _ => None,
            },
            effect: match a {
                Action::Activate { effect, .. } => Some(*effect),
                _ => None,
            },
        })
        .collect();
    let log = session.log();
    View {
        turn: obs.turn,
        phase: describe::phase_name(obs.phase),
        your_turn: obs.turn_player == obs.viewer,
        prompt: prompt(
            &obs,
            matches!(session.actions().first(), Some(Action::Declare { .. })),
        ),
        you: side_view(&obs, pool, obs.me()),
        opponent: side_view(&obs, pool, obs.opponent()),
        hand: obs
            .me()
            .hand
            .iter()
            .map(|c| card_view(&obs, pool, c, false))
            .collect(),
        chain: obs
            .chain
            .iter()
            .map(|l| ChainView {
                name: describe::card_name(pool, l.card).to_string(),
                yours: l.controller == obs.viewer,
                instance: l.instance.0,
                id: l.card.0,
            })
            .collect(),
        attack: obs.attack.map(|(a, t)| AttackView {
            attacker: a.0,
            target: t.map(|t| t.0),
            // Your attack: the attacker is in your Monster Zones.
            yours: obs
                .me()
                .monster_zones
                .iter()
                .flatten()
                .any(|c| c.instance() == a),
        }),
        summon: obs.pending_summon.and_then(|ps| {
            obs.find(ps.card).map(|f| SummonView {
                card: card_view(&obs, pool, f.card, on_field(f.place)),
                yours: ps.player == obs.viewer,
            })
        }),
        choice: choice(session, &obs),
        triggers: obs
            .decision
            .is_some_and(|d| d.player == obs.viewer && d.kind == DecisionKind::Triggers),
        quiet: quiet_window(session, &obs),
        asks: asks(session, &obs),
        actions,
        log: if with_log {
            log[log.len().saturating_sub(LOG_LINES)..].to_vec()
        } else {
            Vec::new()
        },
        log_total: log.len(),
        result: session.result().map(|r| describe::result_sentence(&obs, r)),
    }
}
