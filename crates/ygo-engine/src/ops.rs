//! Operations card scripts call. Every one emits the events it causes
//! and keeps the instance table and zones consistent.

use rand_core::Rng;

use ygo_data::CardKind;

use crate::chain::Pending;
use crate::{
    CardIndex, Effect, EffectKind, Event, Game, GameResult, InstanceId, Lingering, LingeringKind,
    Location, PlayerId, Position, Source, StatMod, Tag, WinReason,
};

/// A continuous modifier on the field: its source and its function.
pub(crate) type Modifier = (Source, fn(&Game, Source, InstanceId) -> StatMod);

/// A continuous negation on the field: its source and its function.
pub(crate) type Negator = (Source, fn(&Game, Source, InstanceId) -> bool);

impl Game {
    pub(crate) fn emit(&mut self, event: Event) {
        self.events.push(event.clone());
        self.recent.push(event);
    }

    /// Draws up to `n` cards for `player`; returns how many were drawn.
    /// A player who must draw and cannot loses once the effect is done
    /// (`Game::advance`), as in the Draw Phase.
    pub fn draw(&mut self, player: PlayerId, n: usize) -> usize {
        let mut drawn = 0;
        for _ in 0..n {
            match self.draw_card(player) {
                Some(card) => {
                    self.emit(Event::Drew { player, card });
                    drawn += 1;
                    self.check_exodia(player);
                }
                None => {
                    self.emit(Event::DeckEmpty { player });
                    self.decked_out[player.index()] = true;
                    break;
                }
            }
        }
        drawn
    }

    /// Removes a card from play (any location) to its owner's banished pile.
    pub fn banish(&mut self, card: InstanceId) {
        if self.token_leaves(card) {
            return;
        }
        let from = self.instances[card.index()].location;
        if from == Location::Banished {
            return;
        }
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let owner = self.instances[card.index()].owner;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Banished;
        inst.position = Position::FaceUp;
        inst.controller = owner;
        inst.turn_set = None;
        inst.turn_entered_field = None;
        self.players[owner.index()].banished.push(card);
        self.emit(Event::Banished { card, from });
    }

    pub fn banished(&self, player: PlayerId) -> &[InstanceId] {
        &self.players[player.index()].banished
    }

    /// A coin toss from the game's seeded RNG; `true` is heads.
    pub fn coin(&mut self, player: PlayerId) -> bool {
        let heads = self.rng.next_u32() & 1 == 1;
        self.emit(Event::CoinTossed { player, heads });
        heads
    }

    /// A uniformly random index below `n` from the game's seeded RNG.
    pub fn random_index(&mut self, n: usize) -> usize {
        (self.rng.next_u64() % n as u64) as usize
    }

    /// Whether both hands are public right now (Ceremonial Bell).
    pub fn hands_revealed(&self) -> bool {
        let mut revealed = false;
        self.for_each_face_up_script(|_, script| {
            if script.has(Tag::RevealHands) {
                revealed = true;
            }
        });
        revealed
    }

    /// Whether `player`'s hand is public right now: both hands are (Ceremonial
    /// Bell), or the opponent has a face-up card that reveals it (The Eye of
    /// Truth).
    pub fn hand_revealed(&self, player: PlayerId) -> bool {
        if self.hooks & crate::pool::HOOK_REVEAL == 0 {
            return false;
        }
        let mut revealed = false;
        self.for_each_face_up_script(|controller, script| {
            if script.has(Tag::RevealHands)
                || (controller != player && script.has(Tag::RevealOpponentHand))
                || (player == self.turn_player && script.has(Tag::RevealTurnPlayerHand))
            {
                revealed = true;
            }
        });
        revealed
    }

    fn for_each_face_up_script(&self, mut f: impl FnMut(PlayerId, &crate::CardScript)) {
        let negators = self.negators();
        for p in PlayerId::BOTH {
            let state = &self.players[p.index()];
            let cards = state
                .monster_zones
                .iter()
                .chain(state.spell_trap_zones.iter())
                .flatten()
                .copied()
                .chain(state.field_zone);
            for card in cards {
                let inst = &self.instances[card.index()];
                if inst.position.is_face_up()
                    && !self.is_absorbed(card)
                    && !self.negated_with(&negators, card)
                    && let Some(script) = self.shared.script(inst.card)
                {
                    f(inst.controller, script);
                }
            }
        }
    }

    pub fn fusion_summons_allowed(&self) -> bool {
        self.shared.rules.summon.fusion_summons
    }

    pub fn ritual_summons_allowed(&self) -> bool {
        self.shared.rules.summon.ritual_summons
    }

    /// Fusion Summons `fusion` from the Extra Deck, sending the materials
    /// (from the hand or field) to the Graveyard first. The caller checks
    /// the materials; this checks `can_special_summon`.
    pub fn fusion_summon(
        &mut self,
        player: PlayerId,
        fusion: InstanceId,
        materials: &[InstanceId],
        position: Position,
    ) -> bool {
        if materials.is_empty() || !self.room_after_leaving(player, materials) {
            return false;
        }
        for &m in materials {
            self.send_to_graveyard(m);
        }
        if !self.special_summon_properly(fusion, player, position) {
            return false;
        }
        self.emit(Event::FusionSummoned {
            player,
            card: fusion,
            materials: materials.to_vec(),
        });
        true
    }

    /// Whether `player` could Special Summon once `leaving` (materials or
    /// tributes) have left: a material on the field frees its zone.
    pub fn room_after_leaving(&self, player: PlayerId, leaving: &[InstanceId]) -> bool {
        self.can_special_summon(player)
            || (leaving.iter().any(|&c| {
                matches!(self.instances[c.index()].location, Location::MonsterZone(_))
                    && self.instances[c.index()].controller == player
            }) && {
                let rules = &self.shared.rules.summon;
                let state = &self.players[player.index()];
                let cap = rules.max_monsters_entering_per_turn;
                !self.summons_locked(player)
                    && (cap == 0 || usize::from(state.monsters_entered) < cap)
                    && (!rules.special_summon_counts_toward_limit
                        || usize::from(state.summons_used) < rules.normal_or_tribute_per_turn)
            })
    }

    /// Ritual Summons `monster` from the hand, tributing `tributes` from
    /// the hand or field. The caller checks the levels.
    pub fn ritual_summon(
        &mut self,
        player: PlayerId,
        monster: InstanceId,
        tributes: &[InstanceId],
        position: Position,
    ) -> bool {
        if !self.room_after_leaving(player, tributes) {
            return false;
        }
        for &t in tributes {
            self.send_to_graveyard(t);
            self.emit(Event::Tributed { player, card: t });
        }
        if !self.special_summon_properly(monster, player, position) {
            return false;
        }
        self.emit(Event::RitualSummoned {
            player,
            card: monster,
            tributes: tributes.to_vec(),
        });
        true
    }

    /// Changes a monster's battle position by an effect; it then counts as
    /// having changed position this turn.
    pub fn set_position(&mut self, card: InstanceId, position: Position) {
        if position == Position::FaceDownDefense && self.face_down_forbidden() {
            return;
        }
        let inst = &mut self.instances[card.index()];
        if !matches!(inst.location, Location::MonsterZone(_)) || inst.position == position {
            return;
        }
        // A change by an effect does not use the monster's own once-per-turn
        // position change; cards that forbid changes say so explicitly.
        let was_face_down = inst.position == Position::FaceDownDefense;
        inst.position = position;
        if was_face_down && position.is_face_up() {
            self.emit(Event::Flipped { card });
        }
        if position == Position::FaceDownDefense {
            // Equip Cards are destroyed when their monster turns face-down,
            // and effects applied to the face-up monster end.
            self.send_equips_to_graveyard(card);
            self.forget_changes(card);
        }
        self.emit(Event::PositionChanged { card, position });
    }

    /// Uses `player`'s "only once per turn" effect of the card named `id`.
    pub fn use_name_once(&mut self, player: PlayerId, id: ygo_data::CardId) {
        self.players[player.index()].names_used.push(id);
    }

    /// Whether `player` already used the once-per-turn effect named `id`.
    pub fn name_used(&self, player: PlayerId, id: ygo_data::CardId) -> bool {
        self.players[player.index()].names_used.contains(&id)
    }

    /// `player` may not activate cards or effects named `id` this turn.
    pub fn lock_name_this_turn(&mut self, player: PlayerId, id: ygo_data::CardId) {
        self.players[player.index()].names_locked.push(id);
    }

    /// Cards `source` has marked (`LingeringKind::Marked`).
    pub fn marked_by(&self, source: InstanceId) -> Vec<InstanceId> {
        self.lingering
            .iter()
            .filter_map(|l| match l.kind {
                LingeringKind::Marked { card } if l.source == source => Some(card),
                _ => None,
            })
            .collect()
    }

    /// Forgets every mark of `source`.
    pub fn clear_marks(&mut self, source: InstanceId) {
        self.lingering
            .retain(|l| !(l.source == source && matches!(l.kind, LingeringKind::Marked { .. })));
    }

    /// Whether `player` can pay an LP cost of `amount`: paying all of their
    /// remaining LP is allowed (and then they lose).
    pub fn can_pay_lp(&self, player: PlayerId, amount: u32) -> bool {
        self.players[player.index()].lp >= amount
    }

    /// Its controller may not change `card`'s position by hand for the rest
    /// of the turn (Curse of Fiend, Dark Zebra).
    pub fn forbid_position_change_this_turn(&mut self, card: InstanceId) {
        self.instances[card.index()].position_changed_this_turn = true;
    }

    /// Tributes a monster for a card's cost or effect.
    pub fn tribute(&mut self, card: InstanceId) {
        let player = self.instances[card.index()].controller;
        self.send_to_graveyard(card);
        self.emit(Event::Tributed { player, card });
    }

    /// Gives `card` an ATK/DEF change that ends with the current damage
    /// calculation (Sanga of the Thunder).
    pub fn modify_during_damage_calculation(
        &mut self,
        source: InstanceId,
        card: InstanceId,
        atk: i32,
        def: i32,
    ) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::DamageCalcStats { card, atk, def },
            expires_turn: u32::MAX,
        });
    }

    /// Schedules `card`'s destruction for the End Phase of turn `turn`.
    pub fn destroy_at_end_of_turn(&mut self, source: InstanceId, card: InstanceId, turn: u32) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::Destroy { card },
            expires_turn: turn,
        });
    }

    /// Forbids `card` from attacking until the End Phase of turn `turn`.
    pub fn forbid_attacks_until(&mut self, source: InstanceId, card: InstanceId, turn: u32) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::CannotAttack { card },
            expires_turn: turn,
        });
    }

    /// Ends the Battle Phase at once (The Unhappy Maiden); the turn goes
    /// on to Main Phase 2.
    pub fn end_battle_phase(&mut self) {
        if matches!(self.phase, crate::Phase::Battle(_)) {
            self.phase = crate::Phase::Battle(crate::BattleStep::End);
            self.emit(Event::PhaseEntered {
                phase: crate::Phase::Battle(crate::BattleStep::End),
            });
            self.destroy_hats();
        }
    }

    /// Whether a face-up card on the field banishes everything sent to the
    /// Graveyard.
    fn banish_instead_of_graveyard(&self) -> bool {
        let mut banish = false;
        self.for_each_face_up_script(|_, script| {
            if script.has(Tag::BanishInsteadOfGraveyard) {
                banish = true;
            }
        });
        banish
    }

    /// Gives `card` a temporary ATK/DEF change until this turn's End Phase.
    pub fn modify_until_end_phase(
        &mut self,
        source: InstanceId,
        card: InstanceId,
        atk: i32,
        def: i32,
    ) {
        let turn = self.turn;
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::Stats { card, atk, def },
            expires_turn: turn,
        });
    }

    /// Sends a card on the field to the Graveyard by a card effect.
    pub fn destroy(&mut self, card: InstanceId, source: InstanceId) {
        if !self.on_field(card)
            || self.shielded.contains(&card)
            || (card != source && self.is_spell(source) && self.unaffected_by_spells(card))
        {
            return;
        }
        self.send_to_graveyard(card);
        self.emit(Event::DestroyedByEffect { card, source });
    }

    /// Sends a card from the Deck (or anywhere) to the Graveyard by an
    /// effect that is not a discard.
    pub fn mill(&mut self, card: InstanceId) {
        self.send_to_graveyard(card);
        self.note_by_effect(card);
    }

    /// Tags a discard or mill with the controller of the resolving effect,
    /// for cards that react to the opponent's effects.
    fn note_by_effect(&mut self, card: InstanceId) {
        if let Some(controller) = self.resolving {
            self.emit(Event::ByEffect { card, controller });
        }
    }

    /// Sends a card from the hand to the Graveyard.
    pub fn discard(&mut self, card: InstanceId) {
        let inst = &self.instances[card.index()];
        if inst.location != Location::Hand {
            return;
        }
        let player = inst.controller;
        self.send_to_graveyard(card);
        self.emit(Event::Discarded { player, card });
        self.note_by_effect(card);
    }

    /// Moves a card from anywhere (Deck, Graveyard, field) to its owner's hand.
    pub fn add_to_hand(&mut self, card: InstanceId) {
        if self.token_leaves(card) {
            return;
        }
        let from = self.instances[card.index()].location;
        if from == Location::Hand || self.send_to_extra_deck_instead(card) {
            return;
        }
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let owner = self.instances[card.index()].owner;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Hand;
        inst.position = Position::FaceDown;
        inst.controller = owner;
        inst.turn_set = None;
        inst.properly_summoned = false;
        inst.turn_entered_field = None;
        self.players[owner.index()].hand.push(card);
        self.emit(Event::AddedToHand {
            player: owner,
            card,
            from,
        });
        self.check_exodia(owner);
    }

    /// Wins the game for `player` if their hand holds all five Exodia
    /// cards and the rules allow it.
    pub(crate) fn check_exodia(&mut self, player: PlayerId) {
        if self.result.is_none() && self.exodia_complete(player) {
            self.finish(GameResult::Win {
                winner: player,
                reason: WinReason::Exodia,
            });
        }
    }

    /// `player`'s hand holds all of Exodia while the rules let it win.
    pub(crate) fn exodia_complete(&self, player: PlayerId) -> bool {
        if !self.shared.rules.win.exodia {
            return false;
        }
        let mut head = false;
        let mut pieces = std::collections::BTreeSet::new();
        for &card in &self.players[player.index()].hand {
            if let Some(script) = self.script(card) {
                if script.has(Tag::ExodiaHead) {
                    head = true;
                }
                if script.has(Tag::ExodiaPiece) {
                    pieces.insert(self.instances[card.index()].card);
                }
            }
        }
        head && pieces.len() >= 4
    }

    /// Shuffles `player`'s Deck with the game's seeded RNG.
    pub fn shuffle_deck(&mut self, player: PlayerId) {
        let deck = &mut self.players[player.index()].deck;
        for i in (1..deck.len()).rev() {
            let j = (self.rng.next_u64() % (i as u64 + 1)) as usize;
            deck.swap(i, j);
        }
        self.emit(Event::DeckShuffled { player });
    }

    /// Cards in `player`'s Deck, top card last.
    pub fn deck(&self, player: PlayerId) -> &[InstanceId] {
        &self.players[player.index()].deck
    }

    pub fn text_version(&self) -> ygo_data::TextVersion {
        self.shared.rules.cards.text_version
    }

    /// Whether `player` may have one more monster Special Summoned now.
    pub fn can_special_summon(&self, player: PlayerId) -> bool {
        let rules = &self.shared.rules.summon;
        let state = &self.players[player.index()];
        let cap = rules.max_monsters_entering_per_turn;
        self.free_monster_zone(player).is_some()
            && !self.summons_locked(player)
            && (cap == 0 || usize::from(state.monsters_entered) < cap)
            && (!rules.special_summon_counts_toward_limit
                || usize::from(state.summons_used) < rules.normal_or_tribute_per_turn)
    }

    /// A monster that must first be summoned a certain way: a Fusion or
    /// Ritual Monster, or one whose script says it cannot be Normal Summoned.
    pub fn needs_proper_summon(&self, card: InstanceId) -> bool {
        let stats = self.stats(card);
        matches!(stats.kind, CardKind::Fusion | CardKind::Ritual)
            || self
                .script(card)
                .is_some_and(|s| s.has(crate::Tag::CannotNormalSummon))
    }

    /// Whether a card effect may Special Summon `card` from where it is: any
    /// monster that needs no proper summon, or one that was properly summoned
    /// and is now in the Graveyard or banished; never one tagged
    /// `OnlyByProcedure`.
    pub fn special_summonable(&self, card: InstanceId) -> bool {
        let inst = &self.instances[card.index()];
        let only_by_procedure = self
            .script(card)
            .is_some_and(|s| s.has(crate::Tag::OnlyByProcedure));
        self.stats(card).is_monster()
            && !only_by_procedure
            && (!self.needs_proper_summon(card)
                || (inst.properly_summoned
                    && matches!(inst.location, Location::Graveyard | Location::Banished)))
    }

    /// Special Summons `card` from wherever it is to `player`'s field.
    /// Returns `false` and does nothing if `can_special_summon` is false or
    /// `card` may not be Special Summoned by an effect (`special_summonable`).
    pub fn special_summon(
        &mut self,
        card: InstanceId,
        player: PlayerId,
        position: Position,
    ) -> bool {
        if !self.special_summonable(card) {
            return false;
        }
        self.special_summon_unchecked(card, player, position)
    }

    /// The summon a card's own text names (Fusion, Ritual, a procedure,
    /// Elegant Egotist for Harpie Lady Sisters): allowed from the hand or
    /// Deck, and it marks the monster as properly summoned.
    pub fn special_summon_properly(
        &mut self,
        card: InstanceId,
        player: PlayerId,
        position: Position,
    ) -> bool {
        let done = self.special_summon_unchecked(card, player, position);
        if done {
            self.instances[card.index()].properly_summoned = true;
        }
        done
    }

    fn special_summon_unchecked(
        &mut self,
        card: InstanceId,
        player: PlayerId,
        position: Position,
    ) -> bool {
        if !self.can_special_summon(player) {
            return false;
        }
        let position = if position == Position::FaceDownDefense && self.face_down_forbidden() {
            Position::FaceUpDefense
        } else {
            position
        };
        self.remove_from_current_place(card);
        let zone = self.free_monster_zone(player).expect("checked above");
        let rules = &self.shared.rules.summon;
        let counts = rules.special_summon_counts_toward_limit;
        let state = &mut self.players[player.index()];
        state.monster_zones[zone] = Some(card);
        state.monsters_entered += 1;
        state.summoned = true;
        if counts {
            state.summons_used += 1;
        }
        let turn = self.turn;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::MonsterZone(zone as u8);
        inst.position = position;
        inst.controller = player;
        inst.turn_entered_field = Some(turn);
        inst.turn_set = None;
        inst.position_changed_this_turn = false;
        inst.attacks_this_turn = 0;
        inst.counter = 0;
        inst.revived_by = None;
        inst.declared = None;
        self.emit(Event::SpecialSummoned {
            player,
            card,
            position,
        });
        true
    }

    /// Moves a monster to `to`'s field, keeping its position. Returns
    /// `false` if `to` has no free Monster Zone.
    pub fn change_control(&mut self, card: InstanceId, to: PlayerId) -> bool {
        let inst = &self.instances[card.index()];
        if !matches!(inst.location, Location::MonsterZone(_)) || inst.controller == to {
            return false;
        }
        let Some(zone) = self.free_monster_zone(to) else {
            return false;
        };
        self.remove_from_current_place(card);
        self.players[to.index()].monster_zones[zone] = Some(card);
        // It did not enter the field: it may change position, and an attack
        // it made this turn still counts.
        let inst = &mut self.instances[card.index()];
        inst.location = Location::MonsterZone(zone as u8);
        inst.controller = to;
        self.emit(Event::ControlChanged { card, to });
        true
    }

    /// Gives a borrowed monster back to `to`; without a free Monster Zone
    /// there it goes to the Graveyard.
    fn give_back(&mut self, card: InstanceId, to: PlayerId) {
        let inst = &self.instances[card.index()];
        if matches!(inst.location, Location::MonsterZone(_))
            && inst.controller != to
            && !self.change_control(card, to)
        {
            self.send_to_graveyard(card);
        }
    }

    pub fn gain_lp(&mut self, player: PlayerId, amount: u32) {
        let state = &mut self.players[player.index()];
        state.lp = state.lp.saturating_add(amount);
        let lp = state.lp;
        self.emit(Event::LifePointsGained { player, amount, lp });
    }

    /// Pays Life Points as a cost. Scripts check affordability in `timing`;
    /// a payment that reaches 0 still ends the game.
    pub fn pay_lp(&mut self, player: PlayerId, amount: u32) {
        let state = &mut self.players[player.index()];
        state.lp = state.lp.saturating_sub(amount);
        let lp = state.lp;
        self.emit(Event::LifePointsPaid { player, amount, lp });
        self.check_life_points();
    }

    /// Inflicts effect damage; the game may end at once.
    pub fn take_damage(&mut self, player: PlayerId, amount: u32) {
        let state = &mut self.players[player.index()];
        state.lp = state.lp.saturating_sub(amount);
        let lp = state.lp;
        self.emit(Event::DamageTaken { player, amount, lp });
        self.check_life_points();
    }

    pub fn add_lingering(&mut self, effect: Lingering) {
        self.lingering.push(effect);
    }

    /// Runs and removes the lingering effects that expire in this End Phase.
    pub(crate) fn expire_lingering(&mut self) {
        let turn = self.turn;
        let due: Vec<Lingering> = self
            .lingering
            .iter()
            .copied()
            .filter(|l| l.expires_turn <= turn)
            .collect();
        self.lingering.retain(|l| l.expires_turn > turn);
        for l in due {
            match l.kind {
                LingeringKind::ReturnControl { card, to } => {
                    self.give_back(card, to);
                }
                LingeringKind::Destroy { card } => {
                    self.destroy(card, l.source);
                }
                // A hat still standing (its destruction was prevented) goes
                // too: it cannot remain outside that Battle Phase.
                LingeringKind::HatMonster { card } => {
                    if matches!(
                        self.instances[card.index()].location,
                        Location::MonsterZone(_)
                    ) {
                        self.send_to_graveyard(card);
                    }
                }
                LingeringKind::Borrowed { card, player } => {
                    if self.players[player.index()].hand.contains(&card) {
                        self.send_to_graveyard(card);
                    }
                }
                LingeringKind::Stats { .. }
                | LingeringKind::PositionLocked { .. }
                | LingeringKind::NoSpellsOrTraps
                | LingeringKind::Negated { .. }
                | LingeringKind::ZoneLocked { .. }
                | LingeringKind::ReturnToHand { .. }
                | LingeringKind::ReturnToField { .. }
                | LingeringKind::CannotAttack { .. }
                | LingeringKind::DamageCalcStats { .. }
                | LingeringKind::Marked { .. }
                | LingeringKind::Race { .. }
                | LingeringKind::StatChangesReversed
                | LingeringKind::MustTribute { .. }
                | LingeringKind::NoBattlePhase { .. }
                | LingeringKind::NoSummons { .. }
                | LingeringKind::BattleShield { .. } => {}
            }
        }
    }

    pub fn lingering(&self) -> &[Lingering] {
        &self.lingering
    }

    // ----- continuous effects -----

    /// Calls `f` for every continuous effect of a face-up card on the
    /// field, without allocating.
    fn for_each_continuous(&self, mut f: impl FnMut(Source, &Effect)) {
        let negators = self.negators();
        for p in PlayerId::BOTH {
            let state = &self.players[p.index()];
            let cards = state
                .monster_zones
                .iter()
                .chain(state.spell_trap_zones.iter())
                .flatten()
                .copied()
                .chain(state.field_zone);
            for card in cards {
                let inst = &self.instances[card.index()];
                if !inst.position.is_face_up()
                    || self.is_absorbed(card)
                    || self.negated_with(&negators, card)
                {
                    continue;
                }
                let Some(script) = self.shared.script(inst.card) else {
                    continue;
                };
                let source = Source {
                    card,
                    controller: inst.controller,
                };
                for effect in &script.effects {
                    if effect.kind == EffectKind::Continuous {
                        f(source, effect);
                    }
                }
            }
        }
    }

    /// Every continuous negation of a face-up card on the field, whether or
    /// not that card is negated itself. Empty, and free, without negators.
    pub(crate) fn negators(&self) -> Vec<Negator> {
        let mut out = Vec::new();
        if self.hooks & crate::pool::HOOK_NEGATE == 0 {
            return out;
        }
        for p in PlayerId::BOTH {
            let state = &self.players[p.index()];
            let cards = state
                .monster_zones
                .iter()
                .chain(state.spell_trap_zones.iter())
                .flatten()
                .copied()
                .chain(state.field_zone);
            for card in cards {
                let inst = &self.instances[card.index()];
                let hooks = self.shared.hooks[inst.card.0 as usize];
                if hooks & crate::pool::HOOK_NEGATE == 0
                    || !inst.position.is_face_up()
                    || self.is_absorbed(card)
                {
                    continue;
                }
                let Some(script) = self.shared.script(inst.card) else {
                    continue;
                };
                for effect in &script.effects {
                    if let Some(negate) = effect.negate {
                        let source = Source {
                            card,
                            controller: inst.controller,
                        };
                        out.push((source, negate));
                    }
                }
            }
        }
        out
    }

    fn negated_this_turn(&self, card: InstanceId) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::Negated { card })
    }

    /// Whether `card`'s effects are negated (and it cannot be activated).
    /// A negator counts unless it is negated itself, looked at one level
    /// deep: Jinzo turns off Imperial Order, so Imperial Order no longer
    /// negates Spells.
    pub fn negated(&self, card: InstanceId) -> bool {
        self.negated_with(&self.negators(), card)
    }

    pub(crate) fn negated_with(&self, negators: &[Negator], card: InstanceId) -> bool {
        if self.negated_this_turn(card) {
            return true;
        }
        let active = |s: Source| {
            !self.negated_this_turn(s.card)
                && !negators.iter().any(|&(t, g)| {
                    t.card != s.card && !self.negated_this_turn(t.card) && g(self, t, s.card)
                })
        };
        negators
            .iter()
            .any(|&(s, f)| s.card != card && f(self, s, card) && active(s))
    }

    /// A negated card may still be activated from the hand or while Set
    /// (it then resolves without effect) when every card negating it
    /// negates effects only (`Tag::NegatesEffectsOnly`: Imperial Order).
    /// A face-up card's effects stay off, and so does a card negated until
    /// the End Phase (Metal Detector, Mystic Probe).
    pub(crate) fn activation_allowed_while_negated(&self, card: InstanceId) -> bool {
        let inst = &self.instances[card.index()];
        let face_up_on_field = inst.position.is_face_up()
            && matches!(
                inst.location,
                Location::MonsterZone(_) | Location::SpellTrapZone(_) | Location::FieldZone
            );
        if face_up_on_field || self.negated_this_turn(card) {
            return false;
        }
        self.negators()
            .into_iter()
            .filter(|&(s, f)| s.card != card && f(self, s, card))
            .all(|(s, _)| {
                self.script(s.card)
                    .is_some_and(|script| script.has(Tag::NegatesEffectsOnly))
            })
    }

    /// Negates `card`'s effects until this turn's End Phase.
    /// `card` takes the Type `source`'s `race` hook names until the End
    /// Phase, while it stays on the field (D. Tribe).
    pub fn change_race_until_end_phase(&mut self, source: InstanceId, card: InstanceId) {
        let turn = self.turn;
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::Race { card },
            expires_turn: turn,
        });
    }

    pub fn negate_until_end_of_turn(&mut self, source: InstanceId, card: InstanceId) {
        let turn = self.turn;
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::Negated { card },
            expires_turn: turn,
        });
    }

    /// Whether a continuous effect forbids `action` (Prohibition).
    pub(crate) fn action_forbidden(&self, action: &crate::Action) -> bool {
        if self.hooks & crate::pool::HOOK_FORBID == 0 {
            return false;
        }
        let mut forbidden = false;
        self.for_each_continuous(|source, effect| {
            if !forbidden && effect.forbid.is_some_and(|f| f(self, source, action)) {
                forbidden = true;
            }
        });
        forbidden
    }

    /// Whether a continuous effect keeps card effects from targeting `card`
    /// (Lord of D.). Checked when an effect is activated.
    pub fn cannot_be_targeted(&self, card: InstanceId) -> bool {
        if self.hooks & crate::pool::HOOK_TARGET == 0 {
            return false;
        }
        let mut shielded = false;
        self.for_each_continuous(|source, effect| {
            if !shielded && effect.untargetable.is_some_and(|f| f(self, source, card)) {
                shielded = true;
            }
        });
        shielded
    }

    /// `card`'s current Type: a face-up monster's may be changed by a
    /// continuous effect (the last one found wins); otherwise its own.
    pub fn race(&self, card: InstanceId) -> &str {
        let inst = &self.instances[card.index()];
        let mut changed = None;
        if self.hooks & crate::pool::HOOK_RACE != 0
            && matches!(inst.location, Location::MonsterZone(_))
            && inst.position.is_face_up()
        {
            self.for_each_continuous(|source, effect| {
                if let Some(f) = effect.race
                    && let Some(r) = f(self, source, card)
                {
                    changed = Some(r);
                }
            });
            // A lasting change applies after the continuous ones.
            for l in &self.lingering {
                if l.kind == (LingeringKind::Race { card })
                    && let Some(f) = self
                        .script(l.source)
                        .and_then(|s| s.effects.iter().find_map(|e| e.race))
                    && let Some(r) = f(
                        self,
                        Source {
                            card: l.source,
                            controller: self.instances[l.source.index()].controller,
                        },
                        card,
                    )
                {
                    changed = Some(r);
                }
            }
        }
        changed.unwrap_or(&self.stats(card).race)
    }

    /// Whether one of `card`'s own continuous effects holds that it is
    /// `hook`'s property now (it must be face-up on the field and not negated).
    fn own_property(&self, card: InstanceId, hook: fn(&Effect) -> Option<crate::SelfHook>) -> bool {
        let inst = &self.instances[card.index()];
        if self.hooks & crate::pool::HOOK_SELF == 0
            || !inst.location.on_field()
            || !inst.position.is_face_up()
            || self.is_absorbed(card)
        {
            return false;
        }
        let Some(script) = self.script(card) else {
            return false;
        };
        let source = Source {
            card,
            controller: inst.controller,
        };
        script
            .effects
            .iter()
            .any(|e| hook(e).is_some_and(|f| f(self, source)))
            && !self.negated(card)
    }

    /// Whether `card` is unaffected by Spell effects right now.
    pub fn unaffected_by_spells(&self, card: InstanceId) -> bool {
        self.own_property(card, |e| e.spell_immune)
    }

    /// Whether `card` cannot be targeted for attacks right now.
    pub fn cannot_be_attacked(&self, card: InstanceId) -> bool {
        self.own_property(card, |e| e.unattackable)
    }

    /// Puts `card` face-up into `player`'s Deck and shuffles it (Parasite
    /// Paracide); it stays its owner's card.
    pub fn put_face_up_in_deck(&mut self, card: InstanceId, player: PlayerId) {
        if self.token_leaves(card) {
            return;
        }
        let from = self.instances[card.index()].location;
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Deck;
        inst.position = Position::FaceUp;
        inst.controller = player;
        inst.turn_set = None;
        inst.properly_summoned = false;
        inst.turn_entered_field = None;
        inst.equipped_to = None;
        inst.counter = 0;
        inst.declared = None;
        self.players[player.index()].deck.insert(0, card);
        self.emit(Event::ReturnedToDeck { player, card });
        self.shuffle_deck(player);
    }

    /// The continuous modifiers currently on the field, collected once so
    /// many cards' stats can be computed without rescanning.
    pub(crate) fn modifiers(&self) -> Vec<Modifier> {
        let mut out = Vec::new();
        self.for_each_continuous(|source, effect| {
            if let Some(modify) = effect.modify {
                out.push((source, modify));
            }
        });
        out
    }

    /// ATK and DEF of `card` under the given modifiers.
    pub(crate) fn stats_with(&self, modifiers: &[Modifier], card: InstanceId) -> (i32, i32) {
        let base = self.stats(card);
        let immune = self.unaffected_by_spells(card);
        let reversed = self.stat_changes_reversed();
        let mut total = self.temporary_mod(card, immune, reversed);
        for (source, modify) in modifiers {
            if immune && self.is_spell(source.card) {
                continue;
            }
            let m = modify(self, *source, card);
            let sign = self.stat_sign(reversed, source.card);
            total.atk += sign * m.atk;
            total.def += sign * m.def;
        }
        ((base.atk + total.atk).max(0), (base.def + total.def).max(0))
    }

    fn is_spell(&self, card: InstanceId) -> bool {
        self.stats(card).kind == CardKind::Spell
    }

    /// Lingering ATK/DEF changes; a card unaffected by Spells ignores those
    /// a Spell gave.
    fn stat_changes_reversed(&self) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::StatChangesReversed)
    }

    /// +1, or -1 while Reverse Trap reverses `source`'s additions.
    fn stat_sign(&self, reversed: bool, source: InstanceId) -> i32 {
        if reversed
            && !self
                .script(source)
                .is_some_and(|s| s.has(Tag::StatsSetOrScaled))
        {
            -1
        } else {
            1
        }
    }

    fn temporary_mod(&self, card: InstanceId, immune: bool, reversed: bool) -> StatMod {
        let mut total = StatMod::default();
        for l in &self.lingering {
            if immune && self.is_spell(l.source) {
                continue;
            }
            match l.kind {
                LingeringKind::Stats { card: c, atk, def }
                | LingeringKind::DamageCalcStats { card: c, atk, def }
                    if c == card =>
                {
                    let sign = self.stat_sign(reversed, l.source);
                    total.atk += sign * atk;
                    total.def += sign * def;
                }
                _ => {}
            }
        }
        total
    }

    fn stat_mod(&self, card: InstanceId) -> StatMod {
        let immune = self.unaffected_by_spells(card);
        let reversed = self.stat_changes_reversed();
        let mut total = self.temporary_mod(card, immune, reversed);
        self.for_each_continuous(|source, effect| {
            if immune && self.is_spell(source.card) {
                return;
            }
            if let Some(modify) = effect.modify {
                let m = modify(self, source, card);
                let sign = self.stat_sign(reversed, source.card);
                total.atk += sign * m.atk;
                total.def += sign * m.def;
            }
        });
        total
    }

    /// Current ATK: base plus every continuous modifier, never below 0.
    pub fn atk(&self, card: InstanceId) -> i32 {
        (self.stats(card).atk + self.stat_mod(card).atk).max(0)
    }

    /// Current DEF: base plus every continuous modifier, never below 0.
    pub fn def(&self, card: InstanceId) -> i32 {
        (self.stats(card).def + self.stat_mod(card).def).max(0)
    }

    /// Runs every continuous `on_attack` hook for a declared attack.
    pub(crate) fn run_attack_hooks(&mut self, attacker: InstanceId) {
        let mut hooks: Vec<(Source, crate::AttackHook)> = Vec::new();
        self.for_each_continuous(|source, effect| {
            if let Some(h) = effect.on_attack {
                hooks.push((source, h));
            }
        });
        for (source, hook) in hooks {
            hook(self, source, attacker);
        }
    }

    /// Runs every continuous `on_battle_damage` hook.
    pub(crate) fn run_battle_damage_hooks(&mut self, damage: crate::BattleDamage) {
        let mut hooks: Vec<(Source, crate::BattleDamageHook)> = Vec::new();
        self.for_each_continuous(|source, effect| {
            if let Some(h) = effect.on_battle_damage {
                hooks.push((source, h));
            }
        });
        for (source, hook) in hooks {
            hook(self, source, damage);
        }
    }

    /// The card a continuous effect destroys instead of `card`, if any.
    pub(crate) fn battle_destruction_replacement(&self, card: InstanceId) -> Option<InstanceId> {
        let mut replacement = None;
        self.for_each_continuous(|source, effect| {
            if replacement.is_none()
                && let Some(f) = effect.replace_battle_destruction
                && let Some(other) = f(self, source, card)
                && self.on_field(other)
            {
                replacement = Some(other);
            }
        });
        replacement
    }

    /// Another card's effect moves a monster into `holder`'s Spell/Trap
    /// zone as an Equip Card attached to `to` (Relinquished): there its own
    /// effects are off. Returns `false` without a free zone.
    pub fn absorb_as_equip(&mut self, card: InstanceId, holder: PlayerId, to: InstanceId) -> bool {
        let equipped = self.equip_itself(card, holder, to);
        if equipped {
            self.instances[card.index()].absorbed = true;
        }
        equipped
    }

    /// A monster becomes an Equip Card attached to `to` by its own effect,
    /// which goes on there (Kiseitai, Cocoon of Evolution). Returns `false`
    /// without a free zone or when `to` is no face-up monster.
    pub fn equip_itself(&mut self, card: InstanceId, holder: PlayerId, to: InstanceId) -> bool {
        let target = &self.instances[to.index()];
        if !matches!(target.location, Location::MonsterZone(_)) || !target.position.is_face_up() {
            return false;
        }
        let Some(zone) = self.free_spell_trap_zone(holder) else {
            return false;
        };
        let was_monster = matches!(
            self.instances[card.index()].location,
            Location::MonsterZone(_)
        );
        self.place_spell_trap(holder, card, zone, Position::FaceUp);
        if was_monster {
            // It is no monster on the field any more: its own Equips go, and
            // so do the effects applied to it.
            self.send_equips_to_graveyard(card);
            self.forget_changes(card);
            self.lingering.retain(
                |l| !matches!(l.kind, LingeringKind::ReturnControl { card: c, .. } if c == card),
            );
        }
        self.instances[card.index()].equipped_to = Some(to);
        self.emit(Event::Equipped { card, to });
        true
    }

    /// Whether `card` is a monster another card holds as an Equip Card: its
    /// own effects are off.
    pub(crate) fn is_absorbed(&self, card: InstanceId) -> bool {
        let inst = &self.instances[card.index()];
        inst.absorbed && matches!(inst.location, Location::SpellTrapZone(_))
    }

    /// The only monster `attacker` may attack, if a continuous effect
    /// says so and that monster is still on the field.
    pub fn attack_lock(&self, attacker: InstanceId) -> Option<InstanceId> {
        let mut lock = None;
        self.for_each_continuous(|source, effect| {
            if lock.is_none()
                && let Some(f) = effect.attack_lock
                && let Some(t) = f(self, source, attacker)
                && self.on_field(t)
            {
                lock = Some(t);
            }
        });
        lock
    }

    /// Protects `card` from destruction until the current chain ends.
    pub fn shield_until_chain_ends(&mut self, card: InstanceId) {
        self.shielded.push(card);
    }

    /// Links a Spell or Trap on the field to a monster without the face-up
    /// requirement of `equip` (Spellbinding Circle); it leaves with it.
    pub fn attach(&mut self, card: InstanceId, to: InstanceId) -> bool {
        if !self.on_field(card)
            || !matches!(
                self.instances[to.index()].location,
                Location::MonsterZone(_)
            )
        {
            return false;
        }
        self.instances[card.index()].equipped_to = Some(to);
        true
    }

    /// Sends a card from the Deck to the Graveyard by an effect `controller`
    /// controls, outside a chain (an attack cost such as Gravekeeper's Servant).
    pub fn mill_by(&mut self, card: InstanceId, controller: PlayerId) {
        self.send_to_graveyard(card);
        self.emit(Event::ByEffect { card, controller });
    }

    /// Changes the targets of the chain link `card` activated (Fairy's Hand Mirror).
    pub fn retarget(&mut self, card: InstanceId, targets: Vec<InstanceId>) -> bool {
        match self.chain.iter_mut().rev().find(|l| l.card == card) {
            Some(link) => {
                link.targets = targets;
                true
            }
            None => false,
        }
    }

    /// LP a player pays to play a card from the hand right now.
    pub fn hand_play_toll(&self) -> u32 {
        let mut toll = 0;
        if self.hooks & crate::pool::HOOK_TOLL == 0 {
            return toll;
        }
        self.for_each_face_up_script(|_, script| {
            if script.has(Tag::HandPlayToll) {
                toll += 500;
            }
        });
        toll
    }

    /// Whether `action` plays a card from the hand.
    pub(crate) fn plays_from_hand(&self, action: &crate::Action) -> bool {
        let card = match action {
            crate::Action::Summon { card, .. }
            | crate::Action::SetSpellTrap { card }
            | crate::Action::ProcedureSummon { card, .. }
            | crate::Action::Activate { card, .. } => *card,
            _ => return false,
        };
        self.instances[card.index()].location == Location::Hand
    }

    /// Whether a continuous or lingering effect forbids changing `card`'s
    /// position.
    pub fn position_locked(&self, card: InstanceId) -> bool {
        let mut locked = self
            .lingering
            .iter()
            .any(|l| matches!(l.kind, LingeringKind::PositionLocked { card: c } if c == card));
        self.for_each_continuous(|source, effect| {
            if !locked && effect.lock_position.is_some_and(|f| f(self, source, card)) {
                locked = true;
            }
        });
        locked
    }

    /// Skips `player`'s next draw in a Draw Phase (Time Seal).
    pub fn skip_next_draw(&mut self, player: PlayerId) {
        self.players[player.index()].skip_draw = true;
    }

    /// Skips `player`'s next Standby Phase (Solomon's Lawbook).
    pub fn skip_next_standby(&mut self, player: PlayerId) {
        self.players[player.index()].skip_standby = true;
    }

    /// Skips `player`'s next turn (Gamble).
    pub fn skip_next_turn(&mut self, player: PlayerId) {
        self.players[player.index()].skip_turn = true;
    }

    /// `card`'s controller cannot change its battle position until the End
    /// Phase of turn `turn`.
    pub fn lock_position_until(&mut self, source: InstanceId, card: InstanceId, turn: u32) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::PositionLocked { card },
            expires_turn: turn,
        });
    }

    /// Neither player may activate or Set a Spell or Trap Card until the End
    /// Phase of turn `turn` (Cold Wave).
    pub fn forbid_spells_and_traps_until(&mut self, source: InstanceId, turn: u32) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::NoSpellsOrTraps,
            expires_turn: turn,
        });
    }

    /// Whether no monster may be Set or turned face-down now (Light of
    /// Intervention).
    pub fn face_down_forbidden(&self) -> bool {
        let mut forbidden = false;
        self.for_each_face_up_script(|_, script| {
            forbidden |= script.has(Tag::NoFaceDownMonsters);
        });
        forbidden
    }

    /// The opponent's monster `player` must Tribute this turn, while it is
    /// still on the field (Soul Exchange).
    pub fn must_tribute(&self, player: PlayerId) -> Option<InstanceId> {
        self.lingering.iter().find_map(|l| match l.kind {
            LingeringKind::MustTribute { player: p, card }
                if p == player
                    && self.instances[card.index()].controller != player
                    && matches!(
                        self.instances[card.index()].location,
                        Location::MonsterZone(_)
                    ) =>
            {
                Some(card)
            }
            _ => None,
        })
    }

    /// Whether `player` may not Summon this turn, only Set (Scapegoat).
    pub fn summons_locked(&self, player: PlayerId) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::NoSummons { player })
    }

    pub(crate) fn battle_phase_forbidden(&self, player: PlayerId) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::NoBattlePhase { player })
    }

    pub(crate) fn spells_and_traps_forbidden(&self) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::NoSpellsOrTraps)
    }

    /// Whether `action` activates or Sets a Spell or Trap Card (from the hand
    /// or face-down), as opposed to using a face-up card's effect.
    pub(crate) fn plays_spell_or_trap(&self, action: &crate::Action) -> bool {
        match action {
            crate::Action::SetSpellTrap { .. } => true,
            crate::Action::Activate { card, .. } => {
                let inst = &self.instances[card.index()];
                !self.stats(*card).is_monster()
                    && (inst.location == Location::Hand || inst.position == Position::FaceDown)
            }
            _ => false,
        }
    }

    /// Lets `player` enter a second Battle Phase from Main Phase 2 of turn
    /// `turn` (Weather Report).
    pub fn grant_extra_battle_phase(&mut self, player: PlayerId, turn: u32) {
        self.extra_battle_phase = Some((player, turn));
    }

    /// Swaps two monsters on opposite sides of the field, each taking the
    /// other's zone (Invader of the Throne).
    pub fn swap_control(&mut self, a: InstanceId, b: InstanceId) -> bool {
        let (ia, ib) = (&self.instances[a.index()], &self.instances[b.index()]);
        let (Location::MonsterZone(za), Location::MonsterZone(zb)) = (ia.location, ib.location)
        else {
            return false;
        };
        let (pa, pb) = (ia.controller, ib.controller);
        if pa == pb {
            return false;
        }
        self.players[pa.index()].monster_zones[za as usize] = Some(b);
        self.players[pb.index()].monster_zones[zb as usize] = Some(a);
        for (card, zone, to) in [(a, zb, pb), (b, za, pa)] {
            let inst = &mut self.instances[card.index()];
            inst.location = Location::MonsterZone(zone);
            inst.controller = to;
            self.emit(Event::ControlChanged { card, to });
        }
        true
    }

    /// Whether a continuous effect makes `attacker` inflict piercing
    /// battle damage (Fairy Meteor Crush).
    pub fn pierces(&self, attacker: InstanceId) -> bool {
        let mut pierce = false;
        self.for_each_continuous(|source, effect| {
            if !pierce && effect.pierce.is_some_and(|f| f(self, source, attacker)) {
                pierce = true;
            }
        });
        pierce
    }

    /// Whether some continuous or lingering effect forbids `card` from attacking.
    pub fn attack_restricted(&self, card: InstanceId) -> bool {
        if self
            .lingering
            .iter()
            .any(|l| matches!(l.kind, LingeringKind::CannotAttack { card: c } if c == card))
        {
            return true;
        }
        let mut restricted = false;
        self.for_each_continuous(|source, effect| {
            if !restricted && effect.restrict.is_some_and(|r| r(self, source, card)) {
                restricted = true;
            }
        });
        restricted
    }

    /// Attaches an Equip Spell on the field to a face-up monster.
    pub fn equip(&mut self, equip: InstanceId, to: InstanceId) -> bool {
        if !matches!(
            self.instances[equip.index()].location,
            Location::SpellTrapZone(_)
        ) || !matches!(
            self.instances[to.index()].location,
            Location::MonsterZone(_)
        ) || !self.instances[to.index()].position.is_face_up()
        {
            return false;
        }
        self.instances[equip.index()].equipped_to = Some(to);
        self.emit(Event::Equipped { card: equip, to });
        true
    }

    /// Moves an Equip Card to another monster (Tailor of the Fickle). One
    /// that holds control (Snatch Steal) gives its monster back and takes
    /// the new one.
    pub fn move_equip(&mut self, equip: InstanceId, to: InstanceId) -> bool {
        let from = self.equip_target(equip);
        if from == Some(to) || !self.equip(equip, to) {
            return false;
        }
        if self
            .script(equip)
            .is_some_and(|s| s.has(Tag::ControlWhileEquipped))
        {
            if let Some(from) = from {
                self.give_back(from, self.instances[from.index()].owner);
            }
            self.change_control(to, self.instances[equip.index()].controller);
        }
        true
    }

    /// Turns a face-down Defense Position monster face-up by an effect.
    /// Its FLIP effect fires in the next window.
    pub fn flip_face_up(&mut self, card: InstanceId) -> bool {
        let inst = &mut self.instances[card.index()];
        if inst.position != Position::FaceDownDefense {
            return false;
        }
        inst.position = Position::FaceUpDefense;
        self.emit(Event::Flipped { card });
        true
    }

    /// Turns a face-down Defense Position monster face-up in `position`
    /// without flipping it: its FLIP effect does not activate (Ceasefire,
    /// Shadow of Eyes).
    pub fn turn_face_up_quietly(&mut self, card: InstanceId, position: Position) -> bool {
        let inst = &mut self.instances[card.index()];
        if inst.position != Position::FaceDownDefense || !position.is_face_up() {
            return false;
        }
        inst.position = position;
        self.emit(Event::PositionChanged { card, position });
        true
    }

    pub fn equip_target(&self, equip: InstanceId) -> Option<InstanceId> {
        self.instances[equip.index()].equipped_to
    }

    /// The monster `card` is an Equip Card on: an Equip Spell's, or that of
    /// a monster equipped to another. A Trap that only holds a monster
    /// (Shadow Spell, Spellbinding Circle) is no Equip Card.
    pub fn equipped_as_equip_card(&self, card: InstanceId) -> Option<InstanceId> {
        let stats = self.stats(card);
        (stats.is_monster() || stats.subtype == crate::SpellTrapType::Equip)
            .then(|| self.equip_target(card))
            .flatten()
    }

    /// Spells and Traps `player` controls on the field, Field Zone included.
    pub fn spells_traps_controlled(&self, player: PlayerId) -> Vec<InstanceId> {
        let state = &self.players[player.index()];
        state
            .spell_trap_zones
            .iter()
            .flatten()
            .copied()
            .chain(state.field_zone)
            .collect()
    }

    pub fn field_spell(&self, player: PlayerId) -> Option<InstanceId> {
        self.players[player.index()].field_zone
    }

    pub fn counter(&self, card: InstanceId) -> u8 {
        self.instances[card.index()].counter
    }

    /// The card whose name `card` declared (Prohibition), while it is on the
    /// field.
    pub fn declared(&self, card: InstanceId) -> Option<CardIndex> {
        self.instances[card.index()]
            .declared
            .filter(|_| self.on_field(card))
    }

    pub fn set_declared(&mut self, card: InstanceId, name: CardIndex) {
        self.instances[card.index()].declared = Some(name);
    }

    pub fn set_counter(&mut self, card: InstanceId, value: u8) {
        self.instances[card.index()].counter = value;
    }

    /// Ties `monster` to the `card` that Special Summoned it; the card
    /// remembers it in its counter.
    pub fn tie_to(&mut self, monster: InstanceId, card: InstanceId) {
        self.instances[monster.index()].revived_by = Some(card);
        self.instances[card.index()].counter = monster.0.wrapping_add(1);
    }

    /// Places a card from anywhere on top of its owner's Deck.
    pub fn place_on_top_of_deck(&mut self, card: InstanceId) {
        if self.token_leaves(card) || self.send_to_extra_deck_instead(card) {
            return;
        }
        self.remove_from_current_place(card);
        let owner = self.instances[card.index()].owner;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Deck;
        inst.position = Position::FaceDown;
        inst.controller = owner;
        inst.turn_set = None;
        inst.properly_summoned = false;
        inst.turn_entered_field = None;
        inst.equipped_to = None;
        inst.counter = 0;
        inst.declared = None;
        self.players[owner.index()].deck.push(card);
        self.emit(Event::PlacedOnTopOfDeck {
            player: owner,
            card,
        });
    }

    /// Returns a card from anywhere to the bottom of its owner's Deck;
    /// the caller shuffles if the card says so.
    pub fn return_to_deck(&mut self, card: InstanceId) {
        if self.token_leaves(card) {
            return;
        }
        let from = self.instances[card.index()].location;
        if from == Location::Deck || self.send_to_extra_deck_instead(card) {
            return;
        }
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let owner = self.instances[card.index()].owner;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Deck;
        inst.position = Position::FaceDown;
        inst.controller = owner;
        inst.turn_set = None;
        inst.properly_summoned = false;
        inst.turn_entered_field = None;
        inst.equipped_to = None;
        inst.counter = 0;
        inst.declared = None;
        self.players[owner.index()].deck.insert(0, card);
        self.emit(Event::ReturnedToDeck {
            player: owner,
            card,
        });
    }

    /// Puts `order` on top of its owner's Deck, the first card topmost.
    /// Every card must already be in that Deck.
    pub fn reorder_top(&mut self, player: PlayerId, order: &[InstanceId]) {
        let deck = &mut self.players[player.index()].deck;
        deck.retain(|c| !order.contains(c));
        for &c in order.iter().rev() {
            deck.push(c);
        }
        self.emit(Event::DeckReordered {
            player,
            count: order.len() as u8,
        });
    }

    /// The top `n` cards of `player`'s Deck, topmost first.
    pub fn top_of_deck(&self, player: PlayerId, n: usize) -> Vec<InstanceId> {
        self.players[player.index()]
            .deck
            .iter()
            .rev()
            .take(n)
            .copied()
            .collect()
    }

    /// `player` looks at `cards` privately (Ancient Telescope); the opponent
    /// only learns that cards were looked at.
    pub fn look_at(&mut self, player: PlayerId, cards: &[InstanceId]) {
        let cards = cards
            .iter()
            .map(|&c| (c, self.shared.pool.get(self.instances[c.index()].card).id))
            .collect();
        self.emit(Event::LookedAt { player, cards });
    }

    /// Stops the attack `attacker` declared, if it is still under way
    /// (a monster that "cannot attack" any more: Shadow Spell).
    pub fn cancel_attack(&mut self, attacker: InstanceId) -> bool {
        if self.current_attack.is_none_or(|(a, _)| a != attacker) {
            return false;
        }
        let before = self.pending.len();
        self.pending.retain(|p| {
            !matches!(p,
                Pending::DamageStep { attacker: a, .. } | Pending::DamageCalc { attacker: a, .. }
                    if *a == attacker)
        });
        if self.pending.len() == before {
            return false;
        }
        self.current_attack = None;
        self.emit(Event::AttackCancelled { attacker });
        // Stopped inside the Damage Step: the battle ends there.
        if self.phase == crate::Phase::Battle(crate::BattleStep::Damage) {
            self.phase = crate::Phase::Battle(crate::BattleStep::Battle);
            self.emit(Event::PhaseEntered { phase: self.phase });
        }
        true
    }

    /// For the rest of this turn, `player` takes no battle damage from the
    /// opponent's monsters and `player`'s monsters cannot be destroyed by
    /// battle (Waboku).
    pub fn shield_from_battle_this_turn(&mut self, source: InstanceId, player: PlayerId) {
        let turn = self.turn;
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::BattleShield { player },
            expires_turn: turn,
        });
    }

    pub(crate) fn battle_shielded(&self, player: PlayerId) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::BattleShield { player })
    }

    /// Sets a Spell or Trap from `player`'s hand by an effect (Dust Tornado);
    /// `false` if there is no room or the card is not in the hand.
    pub fn set_from_hand(&mut self, player: PlayerId, card: InstanceId) -> bool {
        let inst = &self.instances[card.index()];
        let stats = self.shared.pool.get(inst.card);
        if inst.location != Location::Hand || inst.controller != player || stats.is_monster() {
            return false;
        }
        if stats.subtype == crate::SpellTrapType::Field {
            self.place_field_spell(player, card, Position::FaceDown);
        } else {
            let Some(zone) = self.free_spell_trap_zone(player) else {
                return false;
            };
            self.place_spell_trap(player, card, zone, Position::FaceDown);
        }
        self.emit(Event::SetCard { player, card });
        true
    }

    /// Shows cards to both players; the record keeps what was seen.
    pub fn reveal(&mut self, player: PlayerId, cards: &[InstanceId]) {
        self.emit(Event::Revealed {
            player,
            cards: cards.to_vec(),
        });
    }

    /// Puts a Field Spell from the hand into `player`'s Field Zone, face-up
    /// (activated) or face-down (Set). A Field Spell `player` already has
    /// goes to the Graveyard. A face-up one also obeys
    /// `field.field_spells_on_field` (`field_spell_turns_face_up`).
    pub(crate) fn place_field_spell(
        &mut self,
        player: PlayerId,
        card: InstanceId,
        position: Position,
    ) {
        if let Some(old) = self.players[player.index()].field_zone {
            self.send_to_graveyard(old);
        }
        if position == Position::FaceUp {
            self.field_spell_turns_face_up(card);
        }
        self.remove_from_current_place(card);
        self.players[player.index()].field_zone = Some(card);
        let turn = self.turn;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::FieldZone;
        inst.position = position;
        inst.controller = player;
        inst.turn_set = (position == Position::FaceDown).then_some(turn);
        inst.turn_entered_field = Some(turn);
        inst.counter = 0;
        inst.declared = None;
    }

    /// A Field Spell becomes active. With `field_spells_on_field` at 1 (the
    /// classic rule) the other face-up Field Spell, whoever owns it, is
    /// destroyed; with 2, a player's own older one is already replaced.
    pub(crate) fn field_spell_turns_face_up(&mut self, card: InstanceId) {
        let limit = self.shared.rules.field.field_spells_on_field.max(1);
        let mut active: Vec<InstanceId> = PlayerId::BOTH
            .into_iter()
            .filter_map(|p| self.players[p.index()].field_zone)
            .filter(|&c| c != card && self.instances[c.index()].position == Position::FaceUp)
            .collect();
        while active.len() + 1 > limit {
            let victim = active.remove(0);
            self.send_to_graveyard(victim);
            self.emit(Event::DestroyedByEffect {
                card: victim,
                source: card,
            });
        }
    }

    /// Housekeeping when a card leaves the field: its equips go to the
    /// Graveyard. Its counter is kept (Spear Cretin remembers it was
    /// flipped) and reset when it next enters the field. Lingering effects
    /// it created stay, since a resolved Spell's effect outlives the card.
    fn on_leave_field(&mut self, card: InstanceId) {
        // An Equip that took control gives it back as it leaves. It lets go
        // of its monster first: that one may go to the Graveyard (no free
        // zone) and would send its Equips there too.
        if let Some(target) = self.instances[card.index()].equipped_to.take()
            && self
                .script(card)
                .is_some_and(|s| s.has(Tag::ControlWhileEquipped))
        {
            // Only a monster this Equip's controller holds (it may never have
            // got control) that is really still on the field: when the monster
            // itself is leaving, its Equips are cleaned up after it left its
            // zone.
            let holder = self.instances[card.index()].controller;
            let inst = &self.instances[target.index()];
            let (owner, controller) = (inst.owner, inst.controller);
            let still_there = self.players[controller.index()]
                .monster_zones
                .contains(&Some(target));
            if controller == holder && controller != owner && still_there {
                self.give_back(target, owner);
            }
        }
        self.send_equips_to_graveyard(card);
        // A zone lock ends when its source leaves the field (Ground Collapse).
        self.lingering
            .retain(|l| !(l.source == card && matches!(l.kind, LingeringKind::ZoneLocked { .. })));
        self.forget_changes(card);
        self.lingering.retain(|l| {
            !matches!(l.kind,
                LingeringKind::ReturnControl { card: c, .. }
                | LingeringKind::MustTribute { card: c, .. } if c == card)
        });
    }

    /// Ends what effects applied to `card` as it was on the field (it left,
    /// or turned face-down): ATK/DEF and Type changes, locks, a scheduled
    /// destruction, a negation, marks. A card that comes back is a new one,
    /// and its once-per-turn effects may be used again.
    fn forget_changes(&mut self, card: InstanceId) {
        self.instances[card.index()].effect_uses = 0;
        self.lingering.retain(|l| {
            !matches!(l.kind,
                LingeringKind::Stats { card: c, .. }
                | LingeringKind::DamageCalcStats { card: c, .. }
                | LingeringKind::PositionLocked { card: c }
                | LingeringKind::CannotAttack { card: c }
                | LingeringKind::Destroy { card: c }
                | LingeringKind::Negated { card: c }
                | LingeringKind::Race { card: c }
                | LingeringKind::Marked { card: c } if c == card)
        });
    }

    fn send_equips_to_graveyard(&mut self, card: InstanceId) {
        let equips: Vec<InstanceId> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.equipped_to == Some(card) && i.location.on_field())
            .map(|(i, _)| InstanceId(i as u8))
            .collect();
        for e in equips {
            if self
                .script(e)
                .is_some_and(|s| s.has(Tag::StaysWithoutTarget))
            {
                self.instances[e.index()].equipped_to = None;
            } else {
                self.send_to_graveyard(e);
            }
        }
        self.instances[card.index()].equipped_to = None;
    }

    /// An Extra Deck monster that would go to the hand or the Deck goes
    /// back to its owner's Extra Deck instead. Returns whether it did.
    /// A Token sent anywhere off the field stops existing instead.
    /// Returns whether `card` was such a Token.
    fn token_leaves(&mut self, card: InstanceId) -> bool {
        let from = self.instances[card.index()].location;
        if !self.stats(card).token || from == Location::Gone {
            return false;
        }
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Gone;
        inst.position = Position::FaceUp;
        inst.controller = inst.owner;
        inst.turn_set = None;
        inst.turn_entered_field = None;
        inst.equipped_to = None;
        self.emit(Event::TokenRemoved { card });
        true
    }

    /// Special Summons a new Token `id` (from `tokens.json`) to `player`'s
    /// field: a Token instance that is gone is reused, or a new one made.
    /// `None` when the pool has no such Token, `player` has no free Monster
    /// Zone, or the game holds as many cards as instance ids allow.
    pub fn special_summon_token(
        &mut self,
        id: ygo_data::CardId,
        player: PlayerId,
        position: Position,
    ) -> Option<InstanceId> {
        let index = self.shared.pool.index_of(id)?;
        if !self.shared.pool.get(index).token || self.free_monster_zone(player).is_none() {
            return None;
        }
        let reused = self
            .instances
            .iter()
            .position(|i| i.card == index && i.owner == player && i.location == Location::Gone);
        let card = match reused {
            Some(i) => InstanceId(i as u8),
            None if self.instances.len() <= usize::from(u8::MAX) => {
                let mut inst = crate::CardInstance::in_deck(index, player);
                inst.location = Location::Gone;
                self.instances.push(inst);
                InstanceId((self.instances.len() - 1) as u8)
            }
            None => return None,
        };
        self.special_summon_unchecked(card, player, position)
            .then_some(card)
    }

    fn send_to_extra_deck_instead(&mut self, card: InstanceId) -> bool {
        let from = self.instances[card.index()].location;
        if !self.stats(card).is_extra_deck() || from == Location::Extra {
            return false;
        }
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let owner = self.instances[card.index()].owner;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Extra;
        inst.position = Position::FaceDown;
        inst.controller = owner;
        inst.turn_set = None;
        inst.properly_summoned = false;
        inst.turn_entered_field = None;
        self.players[owner.index()].extra.push(card);
        self.emit(Event::ReturnedToExtraDeck {
            player: owner,
            card,
        });
        true
    }

    // ----- queries scripts use -----

    pub fn on_field(&self, card: InstanceId) -> bool {
        self.instances[card.index()].location.on_field()
    }

    pub fn monsters_controlled(&self, player: PlayerId) -> Vec<InstanceId> {
        self.players[player.index()].monsters().collect()
    }

    pub fn graveyard(&self, player: PlayerId) -> &[InstanceId] {
        &self.players[player.index()].graveyard
    }

    pub fn hand(&self, player: PlayerId) -> &[InstanceId] {
        &self.players[player.index()].hand
    }

    pub fn deck_size(&self, player: PlayerId) -> usize {
        self.players[player.index()].deck.len()
    }

    pub fn free_monster_zone(&self, player: PlayerId) -> Option<usize> {
        self.players[player.index()]
            .monster_zones
            .iter()
            .enumerate()
            .position(|(i, z)| z.is_none() && !self.zone_locked(player, i))
    }

    /// Whether an effect forbids using `player`'s Monster Zone `zone`.
    pub fn zone_locked(&self, player: PlayerId, zone: usize) -> bool {
        self.lingering.iter().any(|l| {
            l.kind
                == LingeringKind::ZoneLocked {
                    player,
                    zone: zone as u8,
                }
        })
    }

    /// Locks `player`'s Monster Zone `zone` while `source` is on the field
    /// (or, for a banished source, until the lock is lifted).
    pub fn lock_zone(&mut self, source: InstanceId, player: PlayerId, zone: usize) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::ZoneLocked {
                player,
                zone: zone as u8,
            },
            expires_turn: u32::MAX,
        });
    }

    /// Banishes `card` face-down: only its owner knows it (Lightforce Sword).
    pub fn banish_face_down(&mut self, card: InstanceId) {
        self.banish(card);
        if self.instances[card.index()].location == Location::Banished {
            self.instances[card.index()].position = Position::FaceDown;
        }
    }

    /// Returns the banished `card` to its owner's hand in `player`'s
    /// Standby Phase after `standbys` of them (counting that one).
    pub fn return_to_hand_after_standbys(
        &mut self,
        source: InstanceId,
        card: InstanceId,
        player: PlayerId,
        standbys: u8,
    ) {
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::ReturnToHand {
                card,
                player,
                standbys,
            },
            expires_turn: u32::MAX,
        });
    }

    /// Banishes `player`'s monster `card` until `player`'s next Standby
    /// Phase; its zone cannot be used meanwhile (Dimensionhole).
    pub fn banish_until_next_standby(&mut self, source: InstanceId, card: InstanceId) {
        let inst = &self.instances[card.index()];
        let (player, position) = (inst.controller, inst.position);
        let Location::MonsterZone(zone) = inst.location else {
            return;
        };
        self.banish(card);
        self.lock_zone(card, player, usize::from(zone));
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::ReturnToField {
                card,
                player,
                zone,
                position,
            },
            expires_turn: u32::MAX,
        });
    }

    /// Runs the returns due in `player`'s Standby Phase.
    pub(crate) fn standby_returns(&mut self, player: PlayerId) {
        let mut due = Vec::new();
        for l in self.lingering.iter_mut() {
            match &mut l.kind {
                LingeringKind::ReturnToHand {
                    player: p,
                    standbys,
                    ..
                } if *p == player => {
                    *standbys = standbys.saturating_sub(1);
                    if *standbys == 0 {
                        due.push(*l);
                    }
                }
                LingeringKind::ReturnToField { player: p, .. } if *p == player => due.push(*l),
                _ => {}
            }
        }
        self.lingering.retain(|l| !due.contains(l));
        for l in due {
            match l.kind {
                LingeringKind::ReturnToHand { card, .. } => {
                    if self.instances[card.index()].location == Location::Banished {
                        self.add_to_hand(card);
                    }
                }
                LingeringKind::ReturnToField {
                    card,
                    player,
                    zone,
                    position,
                } => {
                    self.lingering.retain(|x| {
                        !(x.source == card && matches!(x.kind, LingeringKind::ZoneLocked { .. }))
                    });
                    let zone = usize::from(zone);
                    if self.instances[card.index()].location == Location::Banished
                        && self.players[player.index()].monster_zones[zone].is_none()
                    {
                        self.remove_from_current_place(card);
                        self.players[player.index()].monster_zones[zone] = Some(card);
                        let turn = self.turn;
                        let inst = &mut self.instances[card.index()];
                        inst.location = Location::MonsterZone(zone as u8);
                        inst.position = position;
                        inst.controller = player;
                        inst.turn_entered_field = Some(turn);
                        inst.attacks_this_turn = 0;
                        inst.position_changed_this_turn = false;
                        inst.counter = 0;
                        inst.revived_by = None;
                        inst.declared = None;
                        self.emit(Event::ReturnedToField { card });
                    }
                }
                _ => {}
            }
        }
    }

    /// Moves a Spell from the opponent's Graveyard into `player`'s hand
    /// until the End Phase (Graverobber); playing it costs 2000 LP.
    pub fn borrow_to_hand(&mut self, source: InstanceId, card: InstanceId, player: PlayerId) {
        let from = self.instances[card.index()].location;
        self.remove_from_current_place(card);
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Hand;
        inst.position = Position::FaceUp;
        inst.controller = player;
        self.players[player.index()].hand.push(card);
        self.emit(Event::AddedToHand { player, card, from });
        let turn = self.turn;
        self.lingering.push(Lingering {
            source,
            kind: LingeringKind::Borrowed { card, player },
            expires_turn: turn,
        });
    }

    /// Whether `card` is a borrowed card in `player`'s hand.
    pub(crate) fn borrowed_by(&self, card: InstanceId, player: PlayerId) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::Borrowed { card, player })
    }

    /// Puts a Spell or Trap `card` in `player`'s Monster Zone face-down as a
    /// Normal Monster with 0 ATK and DEF (Magical Hats). Mark it with
    /// `mark_hat` once the hats are shuffled.
    pub fn set_as_monster(&mut self, card: InstanceId, player: PlayerId) -> bool {
        if self.face_down_forbidden() {
            return false;
        }
        let Some(zone) = self.free_monster_zone(player) else {
            return false;
        };
        self.remove_from_current_place(card);
        self.players[player.index()].monster_zones[zone] = Some(card);
        let turn = self.turn;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::MonsterZone(zone as u8);
        inst.position = Position::FaceDownDefense;
        inst.controller = player;
        inst.turn_entered_field = Some(turn);
        inst.attacks_this_turn = 0;
        inst.counter = 0;
        inst.revived_by = None;
        inst.declared = None;
        self.emit(Event::SpecialSummoned {
            player,
            card,
            position: Position::FaceDownDefense,
        });
        true
    }

    /// Makes `card` a hat: no effects, destroyed when the Battle Phase ends.
    pub fn mark_hat(&mut self, source: InstanceId, card: InstanceId) {
        let turn = self.turn;
        for kind in [
            LingeringKind::HatMonster { card },
            LingeringKind::Negated { card },
        ] {
            self.lingering.push(Lingering {
                source,
                kind,
                expires_turn: turn,
            });
        }
    }

    /// Whether `card` is a Spell or Trap standing in as a monster.
    pub fn is_hat(&self, card: InstanceId) -> bool {
        self.lingering
            .iter()
            .any(|l| l.kind == LingeringKind::HatMonster { card })
    }

    /// Destroys the hats on the field (the end of the Battle Phase).
    pub(crate) fn destroy_hats(&mut self) {
        let hats: Vec<(InstanceId, InstanceId)> = self
            .lingering
            .iter()
            .filter_map(|l| match l.kind {
                LingeringKind::HatMonster { card } => Some((card, l.source)),
                _ => None,
            })
            .collect();
        for (card, source) in hats {
            if matches!(
                self.instances[card.index()].location,
                Location::MonsterZone(_)
            ) {
                self.destroy(card, source);
            }
        }
    }

    /// Shuffles which of these face-down monsters of one player is which:
    /// each keeps its zone, the cards trade places (Magical Hats). The cards
    /// must all be in that player's Monster Zones: a zone belongs to its
    /// player, so trading across players would move a card to the wrong side.
    pub fn shuffle_set_monsters(&mut self, cards: &[InstanceId]) {
        if let Some(&first) = cards.first() {
            let player = self.instances[first.index()].controller;
            assert!(
                cards.iter().all(|&c| {
                    let inst = &self.instances[c.index()];
                    inst.controller == player && matches!(inst.location, Location::MonsterZone(_))
                }),
                "shuffle_set_monsters: every card must be in one player's Monster Zones"
            );
        }
        self.forget(cards);
        let before: Vec<crate::CardInstance> = cards
            .iter()
            .map(|c| self.instances[c.index()].clone())
            .collect();
        let mut order: Vec<usize> = (0..cards.len()).collect();
        for i in (1..order.len()).rev() {
            let j = self.random_index(i + 1);
            order.swap(i, j);
        }
        for (i, &card) in cards.iter().enumerate() {
            let mut inst = before[order[i]].clone();
            inst.location = before[i].location;
            self.instances[card.index()] = inst;
        }
    }

    pub fn free_spell_trap_zone(&self, player: PlayerId) -> Option<usize> {
        self.players[player.index()]
            .spell_trap_zones
            .iter()
            .position(|z| z.is_none())
    }

    /// Whether a Spell may target this monster, under the owner's rule
    /// that a monster Set this turn is off limits.
    pub fn spell_targetable(&self, card: InstanceId) -> bool {
        let inst = &self.instances[card.index()];
        if !matches!(inst.location, Location::MonsterZone(_)) {
            return false;
        }
        (self.shared.rules.turn.spell_target_monster_set_this_turn
            || inst.turn_set != Some(self.turn))
            && !self.unaffected_by_spells(card)
    }

    // ----- internals shared with the turn machine -----

    pub(crate) fn place_spell_trap(
        &mut self,
        player: PlayerId,
        card: InstanceId,
        zone: usize,
        position: Position,
    ) {
        self.remove_from_current_place(card);
        self.players[player.index()].spell_trap_zones[zone] = Some(card);
        let turn = self.turn;
        let inst = &mut self.instances[card.index()];
        inst.location = Location::SpellTrapZone(zone as u8);
        inst.position = position;
        inst.controller = player;
        inst.turn_set = (position == Position::FaceDown).then_some(turn);
        inst.turn_entered_field = Some(turn);
        inst.counter = 0;
        inst.declared = None;
        inst.absorbed = false;
    }

    /// Detaches a card from whatever list or zone holds it.
    pub(crate) fn remove_from_current_place(&mut self, card: InstanceId) {
        let inst = &self.instances[card.index()];
        let holder = &mut self.players[inst.controller.index()];
        match inst.location {
            Location::Hand => holder.hand.retain(|&c| c != card),
            Location::MonsterZone(z) => holder.monster_zones[z as usize] = None,
            Location::SpellTrapZone(z) => holder.spell_trap_zones[z as usize] = None,
            Location::FieldZone => holder.field_zone = None,
            Location::Deck => holder.deck.retain(|&c| c != card),
            Location::Extra => holder.extra.retain(|&c| c != card),
            Location::Banished => {
                let owner = inst.owner;
                self.players[owner.index()].banished.retain(|&c| c != card);
            }
            Location::Graveyard => {
                let owner = inst.owner;
                self.players[owner.index()].graveyard.retain(|&c| c != card);
            }
            Location::Gone => {}
        }
    }

    /// Moves a card from wherever it is to its owner's Graveyard.
    pub(crate) fn send_to_graveyard(&mut self, card: InstanceId) {
        if self.token_leaves(card) {
            return;
        }
        let from = self.instances[card.index()].location;
        if from == Location::Graveyard {
            return;
        }
        if self.banish_instead_of_graveyard() {
            self.banish(card);
            return;
        }
        let was_own_monster = matches!(from, Location::MonsterZone(_))
            && self.instances[card.index()].controller == self.instances[card.index()].owner;
        self.remove_from_current_place(card);
        if from.on_field() {
            self.on_leave_field(card);
        }
        let inst = &mut self.instances[card.index()];
        let owner = inst.owner;
        if was_own_monster {
            let count = &mut self.players[owner.index()].monsters_to_graveyard;
            *count = count.saturating_add(1);
        }
        let inst = &mut self.instances[card.index()];
        inst.location = Location::Graveyard;
        inst.position = Position::FaceUp;
        inst.controller = owner;
        inst.turn_set = None;
        inst.turn_entered_field = None;
        self.players[owner.index()].graveyard.push(card);
        self.emit(Event::SentToGraveyard { card, from });
    }
}
