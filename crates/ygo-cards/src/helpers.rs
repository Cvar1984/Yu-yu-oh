//! Small helpers the card scripts share.

use ygo_engine::{CardScript, Effect, Game, InstanceId, PlayerId, Source, TargetSets};

/// A script with one effect and no tags.
pub(crate) fn single(effect: Effect) -> CardScript {
    CardScript {
        tags: Vec::new(),
        effects: vec![effect],
    }
}

/// Each card as a target set of its own.
pub(crate) fn singles(cards: impl IntoIterator<Item = InstanceId>) -> TargetSets {
    cards.into_iter().map(|c| vec![c]).collect()
}

/// All `k`-subsets of `items`, in order.
pub(crate) fn subsets(items: &[InstanceId], k: usize) -> TargetSets {
    fn go(
        items: &[InstanceId],
        k: usize,
        start: usize,
        cur: &mut Vec<InstanceId>,
        out: &mut TargetSets,
    ) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..items.len() {
            cur.push(items[i]);
            go(items, k, i + 1, cur, out);
            cur.pop();
        }
    }
    let mut out = Vec::new();
    go(items, k, 0, &mut Vec::new(), &mut out);
    out
}

pub(crate) fn all_monsters(g: &Game) -> Vec<InstanceId> {
    PlayerId::BOTH
        .into_iter()
        .flat_map(|p| g.monsters_controlled(p))
        .collect()
}

pub(crate) fn all_spells_traps(g: &Game) -> Vec<InstanceId> {
    PlayerId::BOTH
        .into_iter()
        .flat_map(|p| g.spells_traps_controlled(p))
        .collect()
}

pub(crate) fn face_up_on_field(g: &Game, card: InstanceId) -> bool {
    g.on_field(card) && g.instance(card).position.is_face_up()
}

pub(crate) fn hand_without_self(g: &Game, s: Source) -> Vec<InstanceId> {
    g.hand(s.controller)
        .iter()
        .copied()
        .filter(|&c| c != s.card)
        .collect()
}

/// The monster a card's `counter` remembers (stored as id + 1).
pub(crate) fn remembered(g: &Game, card: InstanceId) -> Option<InstanceId> {
    match g.counter(card) {
        0 => None,
        n => Some(InstanceId(n - 1)),
    }
}
