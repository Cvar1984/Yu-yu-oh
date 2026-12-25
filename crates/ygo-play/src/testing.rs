//! Test helpers: checking that text shown to a player names no card hidden
//! from them. Built only with the `test-support` feature.

use ygo_data::CardId;
use ygo_engine::{Action, CardIndex, Observation, Shared, VisibleCard};

use crate::describe;

/// Names of every card the viewer can see right now.
pub fn visible_names<'a>(obs: &Observation, shared: &'a Shared) -> Vec<&'a str> {
    let mut ids: Vec<CardId> = Vec::new();
    let mut add = |c: &VisibleCard| {
        if let VisibleCard::Known { card, .. } = c {
            ids.push(*card);
        }
    };
    for side in &obs.sides {
        side.hand
            .iter()
            .chain(&side.graveyard)
            .chain(&side.banished)
            .chain(&side.extra)
            .for_each(&mut add);
        side.monster_zones
            .iter()
            .chain(&side.spell_trap_zones)
            .flatten()
            .for_each(&mut add);
        side.field_zone.iter().for_each(&mut add);
    }
    obs.revealed.iter().for_each(&mut add);
    ids.extend(obs.chain.iter().map(|l| l.card));
    ids.iter()
        .map(|&id| describe::card_name(&shared.pool, id))
        .collect()
}

/// `text` without the offers to declare a card name: they list every name
/// in the game and so tell nothing about hidden cards.
pub fn without_declarations(text: &str, actions: &[Action], shared: &Shared) -> String {
    let mut names: Vec<&str> = actions
        .iter()
        .filter_map(|a| match a {
            Action::Declare { card } => Some(describe::card_name(&shared.pool, *card)),
            _ => None,
        })
        .collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    names.iter().fold(text.to_string(), |t, n| {
        t.replace(&format!("Declare {n}"), "Declare #")
    })
}

/// Fails if `text` names any card except those `obs` shows.
pub fn assert_no_hidden_names(text: &str, obs: &Observation, shared: &Shared) {
    assert_no_hidden_names_across(text, &[obs], shared);
}

/// Fails if `text` names any card that none of `observations` shows (log
/// lines about one action may name a card as it was seen before it).
pub fn assert_no_hidden_names_across(text: &str, observations: &[&Observation], shared: &Shared) {
    let mut visible: Vec<&str> = observations
        .iter()
        .flat_map(|o| visible_names(o, shared))
        .collect();
    visible.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut rest = text.to_string();
    for name in &visible {
        rest = rest.replace(name, "#");
    }
    for i in 0..shared.pool.len() as u16 {
        let name = &shared.pool.get(CardIndex(i)).name;
        assert!(
            !rest.contains(name.as_str()),
            "hidden card {name:?} named in:\n{text}"
        );
    }
}
