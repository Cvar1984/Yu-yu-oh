//! The race (ADR-0002): every candidate plays a few games against each
//! gauntlet deck, the best few play more, the best of those wins. Every
//! candidate gets the same seeds, so the comparison is paired.

use crate::arena::{Arena, score};
use ygo_data::Deck;

/// Opponent `j` of a stage plays on the stage seed plus `j × OPPONENT_STRIDE`,
/// so the games of one stage never share a seed.
pub const OPPONENT_STRIDE: u64 = 1_000_000;

/// What a race found.
#[derive(Debug, Clone, PartialEq)]
pub struct Race {
    /// The winner's index in the candidates.
    pub best: usize,
    /// Every candidate's score in the first stage.
    pub first: Vec<f64>,
    /// The finalists' indices and second-stage scores, best first.
    pub finalists: Vec<(usize, f64)>,
}

/// `deck`'s mean score against the gauntlet, `games` games per opponent.
pub fn gauntlet_score(
    arena: &dyn Arena,
    deck: &Deck,
    gauntlet: &[Deck],
    games: u32,
    seed: u64,
) -> Result<f64, String> {
    let mut total = 0.0;
    for (j, opponent) in gauntlet.iter().enumerate() {
        let r = arena.play(
            deck,
            opponent,
            games,
            seed.wrapping_add(j as u64 * OPPONENT_STRIDE),
        )?;
        total += score(&r);
    }
    Ok(total / gauntlet.len().max(1) as f64)
}

/// Stage 1 with `games[0]` games per opponent on `seeds[0]`; the best
/// `finalists` play stage 2 with `games[1]` on `seeds[1]`. Ties go to the
/// earlier candidate.
pub fn race(
    arena: &dyn Arena,
    candidates: &[Deck],
    gauntlet: &[Deck],
    games: [u32; 2],
    finalists: usize,
    seeds: [u64; 2],
) -> Result<Race, String> {
    if candidates.is_empty() {
        return Err("a race needs candidates".into());
    }
    let first = candidates
        .iter()
        .map(|c| gauntlet_score(arena, c, gauntlet, games[0], seeds[0]))
        .collect::<Result<Vec<_>, _>>()?;
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| first[b].total_cmp(&first[a]));
    order.truncate(finalists.max(1));
    let mut finals = order
        .into_iter()
        .map(|i| {
            Ok((
                i,
                gauntlet_score(arena, &candidates[i], gauntlet, games[1], seeds[1])?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    finals.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(Race {
        best: finals[0].0,
        first,
        finalists: finals,
    })
}
