//! The cards a deck may take, and which may come next.

use std::collections::HashMap;
use std::sync::Arc;

use ygo_data::{Bundle, CardId, Collection, Deck, DeckEntry};
use ygo_engine::{CardStats, DeckList, Shared};

/// Which monsters a lock card stops.
type Stops = fn(&CardStats) -> bool;

/// Cards that stop both players' monsters from attacking, and which
/// monsters they stop. A deck may not hold one that would stop more than
/// half of its own (owner, 2026-11-22: such decks win only because the
/// opponent never breaks the lock).
const SELF_LOCKS: [(CardId, Stops); 2] = [
    (CardId(85742772), |c| c.level >= 4),  // Gravity Bind
    (CardId(44656491), |c| c.atk >= 1500), // Messenger of Peace
];

/// Polymerization: without it the Extra Deck is dead weight.
const POLYMERIZATION: CardId = CardId(24094653);

pub struct Pool {
    pub shared: Arc<Shared>,
    /// Main Deck cards and the copies a deck may hold, by card id.
    main: Vec<(CardId, usize)>,
    /// The same for the Extra Deck.
    extra: Vec<(CardId, usize)>,
}

impl Pool {
    /// Every card up to the ban list's limit (owner, 2026-12-24: their
    /// cards are complete), or with a `collection` only its cards and
    /// copies.
    pub fn new(bundle: &Bundle, shared: Arc<Shared>, collection: Option<&Collection>) -> Self {
        let owned: Option<HashMap<CardId, usize>> =
            collection.map(|c| c.cards.iter().map(|o| (o.id, o.copies)).collect());
        let default = bundle.rules.deck.default_copy_limit;
        let (mut main, mut extra) = (Vec::new(), Vec::new());
        for card in bundle.cards.iter() {
            let limit = bundle.banlist.limit_for(card.id, default);
            let copies = match &owned {
                Some(owned) => limit.min(owned.get(&card.id).copied().unwrap_or(0)),
                None => limit,
            };
            if copies == 0 {
                continue;
            }
            if card.card_type.is_extra_deck() {
                extra.push((card.id, copies));
            } else {
                main.push((card.id, copies));
            }
        }
        main.sort_unstable();
        extra.sort_unstable();
        Self {
            shared,
            main,
            extra,
        }
    }

    /// The size of the decks built: the fewest cards the rules allow, so
    /// the best cards are drawn most often.
    pub fn size(&self) -> usize {
        self.shared.rules.deck.main_min
    }

    fn stats(&self, card: CardId) -> &CardStats {
        let pool = &self.shared.pool;
        pool.get(pool.index_of(card).expect("a card of the pool"))
    }

    /// The cards that may join `picked`, by card id. Every deck on the way
    /// keeps the limits, so a full one is legal.
    pub fn options(&self, picked: &[CardId]) -> Vec<CardId> {
        if picked.len() >= self.size() {
            return Vec::new();
        }
        let mut with = picked.to_vec();
        self.main
            .iter()
            .filter(|(card, limit)| {
                with.push(*card);
                let allowed = with.iter().filter(|c| *c == card).count() <= *limit
                    && !self.locks_itself(&with);
                with.pop();
                allowed
            })
            .map(|(card, _)| *card)
            .collect()
    }

    /// Whether `main` holds a lock card that stops more than half of its
    /// own monsters.
    pub fn locks_itself(&self, main: &[CardId]) -> bool {
        SELF_LOCKS.iter().any(|(lock, stops)| {
            main.contains(lock) && {
                let monsters = main.iter().map(|&c| self.stats(c));
                let monsters: Vec<_> = monsters.filter(|c| c.is_monster()).collect();
                2 * monsters.iter().filter(|c| stops(c)).count() > monsters.len()
            }
        })
    }

    /// The Extra Deck for `main`: it costs nothing to have, so one of each
    /// Fusion Monster whose materials are in `main`, strongest first, when
    /// Polymerization is.
    pub fn extra_for(&self, main: &[CardId]) -> Vec<CardId> {
        if !main.contains(&POLYMERIZATION) {
            return Vec::new();
        }
        let copies = |id: CardId| main.iter().filter(|&&c| c == id).count();
        let mut extra: Vec<&CardStats> = self
            .extra
            .iter()
            .map(|(card, _)| self.stats(*card))
            .filter(|c| {
                // One name means two copies of it (Twin-Headed Thunder
                // Dragon: "Thunder Dragon" twice).
                let each = if c.names.len() == 1 { 2 } else { 1 };
                let materials = c.names.iter().map(|&n| self.shared.pool.get(n).id);
                !c.names.is_empty() && materials.into_iter().all(|m| copies(m) >= each)
            })
            .collect();
        extra.sort_by_key(|c| (std::cmp::Reverse(c.atk), c.id));
        extra.truncate(self.shared.rules.deck.extra_max);
        extra.iter().map(|c| c.id).collect()
    }

    /// `main` with its Extra Deck, ready to play.
    pub fn list(&self, main: &[CardId]) -> DeckList {
        DeckList {
            main: main.to_vec(),
            extra: self.extra_for(main),
        }
    }

    /// `main` as a deck file's contents, with its Extra Deck: monsters,
    /// Spells, Traps, each by name.
    pub fn deck(&self, name: &str, played_by: Option<&str>, main: &[CardId]) -> Deck {
        let entries = |cards: &[CardId]| {
            let mut counts: HashMap<CardId, usize> = HashMap::new();
            for &c in cards {
                *counts.entry(c).or_default() += 1;
            }
            let mut cards: Vec<(&CardStats, usize)> = counts
                .into_iter()
                .map(|(c, count)| (self.stats(c), count))
                .collect();
            let kind = |c: &CardStats| ygo_data::CardKind::ALL.iter().position(|k| *k == c.kind);
            cards.sort_by_key(|(c, _)| {
                let group = if c.is_monster() { None } else { kind(c) };
                (group, c.name.clone())
            });
            cards
                .into_iter()
                .map(|(c, count)| DeckEntry {
                    id: c.id,
                    name: Some(c.name.clone()),
                    count,
                })
                .collect()
        };
        Deck {
            schema_version: ygo_data::SCHEMA_VERSION,
            name: name.to_string(),
            played_by: played_by.map(str::to_string),
            notes: None,
            main: entries(main),
            extra: entries(&self.extra_for(main)),
        }
    }
}
