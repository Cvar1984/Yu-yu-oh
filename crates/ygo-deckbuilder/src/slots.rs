//! Decks by slot, and mutations that keep every other card in its slot.
//!
//! The engine deals a Main Deck by slot: its seeded shuffle depends only on
//! the deck's length. A mutant whose new card takes the old card's slot is
//! therefore dealt exactly as its parent on the same seed until the new
//! card shows up, which makes a comparison on shared seeds 4 to 5 times
//! less noisy than with a re-sorted deck (measured, ADR-0002).

use std::collections::BTreeSet;

use rand_chacha::ChaCha8Rng;
use rand_core::Rng;
use ygo_data::{Bundle, CardId, Deck, DeckEntry, SCHEMA_VERSION, Style, check_deck};

fn pick(rng: &mut ChaCha8Rng, n: usize) -> usize {
    (rng.next_u64() % n as u64) as usize
}

/// Main Deck cards of the pool, in id order.
fn main_deck_cards(bundle: &Bundle) -> Vec<CardId> {
    let mut ids: Vec<CardId> = bundle
        .cards
        .iter()
        .filter(|c| !c.card_type.is_extra_deck())
        .map(|c| c.id)
        .collect();
    ids.sort();
    ids
}

/// The Main Deck, one card per slot, in the order the engine deals it.
pub fn slots(deck: &Deck) -> Vec<CardId> {
    deck.main
        .iter()
        .flat_map(|e| std::iter::repeat_n(e.id, e.count))
        .collect()
}

/// Deck entries for these slots: neighbouring copies of a card share an
/// entry, so the slot order survives a save.
fn entries(slots: &[CardId], bundle: &Bundle) -> Vec<DeckEntry> {
    let mut out: Vec<DeckEntry> = Vec::new();
    for &id in slots {
        match out.last_mut() {
            Some(e) if e.id == id => e.count += 1,
            _ => out.push(DeckEntry {
                id,
                name: bundle.cards.get(id).map(|c| c.name.clone()),
                count: 1,
            }),
        }
    }
    out
}

/// `deck` with `swaps` Main Deck slots given another card: half the time
/// another copy of a card already in the deck, else any Main Deck card of
/// the pool, under the copy limits and, if given, the style's rule (a swap
/// that would break it is not made). Every other card keeps its slot.
/// `None` if the result is not legal (cards, ban list, deck rules) or
/// fewer swaps were found.
pub fn mutate(
    deck: &Deck,
    name: String,
    bundle: &Bundle,
    style: Option<&Style>,
    swaps: usize,
    rng: &mut ChaCha8Rng,
) -> Option<Deck> {
    let pool = main_deck_cards(bundle);
    let default_limit = bundle.rules.deck.default_copy_limit;
    let mut main = slots(deck);
    if main.is_empty() {
        return None;
    }
    let extra = |id: CardId| {
        deck.extra
            .iter()
            .filter(|e| e.id == id)
            .map(|e| e.count)
            .sum::<usize>()
    };
    let build = |main: &[CardId]| Deck {
        schema_version: SCHEMA_VERSION,
        name: name.clone(),
        // Any card of the pool, like the enemy decks.
        played_by: Some("enemy".to_string()),
        notes: None,
        main: entries(main, bundle),
        extra: deck.extra.clone(),
    };
    let mut done = 0;
    for _ in 0..swaps * 50 {
        if done == swaps {
            break;
        }
        let slot = pick(rng, main.len());
        let out = main[slot];
        let inn = if rng.next_u64().is_multiple_of(2) {
            let present: Vec<CardId> = main
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            present[pick(rng, present.len())]
        } else {
            pool[pick(rng, pool.len())]
        };
        if inn == out {
            continue;
        }
        let limit = bundle.banlist.limit_for(inn, default_limit);
        if main.iter().filter(|&&c| c == inn).count() + extra(inn) + 1 > limit {
            continue;
        }
        main[slot] = inn;
        if style.is_some_and(|s| s.broken(&build(&main), &bundle.cards).is_some()) {
            main[slot] = out;
            continue;
        }
        done += 1;
    }
    let mutant = build(&main);
    let legal = check_deck(&mutant, &bundle.cards, &bundle.banlist, &bundle.rules, None).is_empty();
    (done == swaps && legal).then_some(mutant)
}

/// A random legal deck of `size` Main Deck cards and `extra` Extra Deck
/// cards from the whole pool under the ban list: each draw is a card the
/// deck may still hold, taken in 1 to its remaining copies (so decks hold
/// pairs and triples like built decks, not only single copies). Training
/// on such decks teaches the network cards it never met in a built deck.
/// `None` if the result fails the deck check (`size` outside the deck
/// rules).
pub fn random_deck(
    name: String,
    bundle: &Bundle,
    size: usize,
    extra: usize,
    rng: &mut ChaCha8Rng,
) -> Option<Deck> {
    let default_limit = bundle.rules.deck.default_copy_limit;
    let limit = |id: CardId| bundle.banlist.limit_for(id, default_limit);
    let mut main: Vec<CardId> = Vec::with_capacity(size);
    let mut pool = main_deck_cards(bundle);
    while main.len() < size && !pool.is_empty() {
        let id = pool.swap_remove(pick(rng, pool.len()));
        let room = limit(id).min(size - main.len());
        if room > 0 {
            main.extend(std::iter::repeat_n(id, 1 + pick(rng, room)));
        }
    }
    main.sort();
    let mut fusions: Vec<CardId> = bundle
        .cards
        .iter()
        .filter(|c| c.card_type.is_extra_deck() && limit(c.id) > 0)
        .map(|c| c.id)
        .collect();
    fusions.sort();
    let mut extras: Vec<CardId> = (0..extra.min(fusions.len()))
        .map(|_| fusions.swap_remove(pick(rng, fusions.len())))
        .collect();
    extras.sort();
    let deck = Deck {
        schema_version: SCHEMA_VERSION,
        name,
        // Any card of the pool, like the enemy decks.
        played_by: Some("enemy".to_string()),
        notes: None,
        main: entries(&main, bundle),
        extra: entries(&extras, bundle),
    };
    let legal = check_deck(&deck, &bundle.cards, &bundle.banlist, &bundle.rules, None).is_empty();
    legal.then_some(deck)
}
