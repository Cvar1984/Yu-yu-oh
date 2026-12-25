//! What keeps each deck style while the deck builder swaps cards
//! (`data/styles.json`, owner 2026-12-07 and 2026-12-15): a theme (at least
//! so many Main Deck monsters of one Attribute or Type) and locked cards
//! (at least so many copies each).

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{CardDb, DataError, Deck, DeckEntry};

/// At least `min_monsters` Main Deck monsters of this Attribute or this
/// Type (exactly one of the two).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribute: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub race: Option<String>,
    pub min_monsters: usize,
}

/// One style: its fixed deck (a file in `data/decks/`) and its rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub name: String,
    pub deck: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    /// Cards the deck always keeps, at least `count` copies each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<DeckEntry>,
}

/// `data/styles.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Styles {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub styles: Vec<Style>,
}

impl Theme {
    /// How many of `deck`'s Main Deck monsters have the theme.
    pub fn monsters(&self, deck: &Deck, cards: &CardDb) -> usize {
        deck.main
            .iter()
            .filter(|e| {
                cards.get(e.id).is_some_and(|c| {
                    c.card_type.is_monster()
                        && (self.attribute.is_some() && c.attribute == self.attribute
                            || self.race.as_deref() == Some(c.race.as_str()))
                })
            })
            .map(|e| e.count)
            .sum()
    }
}

impl Style {
    /// Why `deck` breaks this style's rule, or `None` if it keeps it.
    pub fn broken(&self, deck: &Deck, cards: &CardDb) -> Option<String> {
        if let Some(t) = &self.theme {
            let n = t.monsters(deck, cards);
            if n < t.min_monsters {
                return Some(format!(
                    "{n} theme monsters, at least {} needed",
                    t.min_monsters
                ));
            }
        }
        let copies = deck.copies();
        for l in &self.locked {
            let n = copies.get(&l.id).copied().unwrap_or(0);
            if n < l.count {
                return Some(format!(
                    "{n} copies of locked card {}, at least {} needed",
                    l.id, l.count
                ));
            }
        }
        None
    }
}

impl Styles {
    pub fn load(path: &Path) -> Result<Self, DataError> {
        Self::parse(&crate::read_text(path)?, path)
    }

    /// Reads `styles.json` text; `origin` names it in errors.
    pub fn parse(text: &str, origin: &Path) -> Result<Self, DataError> {
        let styles: Self = crate::parse_json(text, origin)?;
        crate::check_schema("styles", styles.schema_version)?;
        Ok(styles)
    }

    /// Names are unique; a theme names exactly one of Attribute and Type;
    /// locked cards exist, appear once per style and keep at least one
    /// copy; each style's deck (in `decks_dir`) loads and keeps its rule.
    pub fn validate(&self, cards: &CardDb, decks_dir: &Path) -> Result<(), DataError> {
        let mut names = HashSet::new();
        for s in &self.styles {
            let invalid = |reason: String| DataError::InvalidStyle {
                style: s.name.clone(),
                reason,
            };
            if !names.insert(&s.name) {
                return Err(invalid("named twice".into()));
            }
            if let Some(t) = &s.theme
                && t.attribute.is_some() == t.race.is_some()
            {
                return Err(invalid(
                    "a theme names exactly one of attribute and race".into(),
                ));
            }
            let mut seen = HashSet::new();
            for l in &s.locked {
                if !cards.contains(l.id) {
                    return Err(DataError::UnknownCard {
                        file: "styles",
                        id: l.id,
                    });
                }
                if !seen.insert(l.id) {
                    return Err(DataError::DuplicateEntry {
                        file: "styles",
                        id: l.id,
                    });
                }
                if l.count == 0 {
                    return Err(invalid(format!("locked card {} with 0 copies", l.id)));
                }
            }
            let deck = Deck::load(&decks_dir.join(&s.deck))?;
            if let Some(reason) = s.broken(&deck, cards) {
                return Err(invalid(format!("its deck {}: {reason}", s.deck)));
            }
        }
        Ok(())
    }
}
