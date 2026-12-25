//! The run (`docs/m8-design.md` 3.1): one lane per style, played
//! round-robin. A round proposes candidates, races them, and keeps the
//! winner only when the confirmation test on fresh seeds says it is better.
//! The state holds decks and numbers, never games, and is saved whole after
//! each round, so a stopped run resumes where it stopped.

use std::path::Path;

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use ygo_data::{Bundle, CardId, Deck, Style};

use crate::arena::Arena;
use crate::mix;
use crate::race::{OPPONENT_STRIDE, race};
use crate::slots::{mutate, slots};
use crate::test::{Look, Verdict, look, verdict};

pub const BUILD_SCHEMA_VERSION: u32 = 1;

/// How a round searches (ADR-0002). Stored in the state, so a resumed run
/// keeps them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Candidates proposed a round.
    pub candidates: usize,
    /// Each candidate swaps 1 to this many cards.
    pub max_swaps: usize,
    /// Games per gauntlet deck in the race's two stages.
    pub race: [u32; 2],
    /// Candidates that reach the race's second stage.
    pub finalists: usize,
    /// Games per gauntlet deck in one look of the confirmation.
    pub look_games: u32,
    /// Looks before an undecided test refuses.
    pub looks: usize,
    /// The bound of every look (Pocock: 2.361 for 4 looks at 5%).
    pub z: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            candidates: 16,
            max_swaps: 3,
            race: [16, 48],
            finalists: 4,
            look_games: 42,
            looks: 4,
            z: 2.361,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        let positive = self.candidates > 0
            && self.max_swaps > 0
            && self.race.iter().all(|&g| g > 0)
            && self.finalists > 0
            && self.look_games > 0
            && self.looks > 0
            && self.z > 0.0;
        if !positive {
            return Err(format!("every build setting must be above 0: {self:?}"));
        }
        Ok(())
    }
}

/// A card the round's winner put in a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swap {
    pub slot: usize,
    pub out: CardId,
    #[serde(rename = "in")]
    pub inn: CardId,
}

/// One round of one lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Round {
    /// Candidates proposed; fewer than 2 skips the round.
    pub candidates: usize,
    /// The race winner's swaps.
    pub swaps: Vec<Swap>,
    /// The finalists' second-stage scores, best first.
    pub race: Vec<f64>,
    /// Each look of the confirmation: the paired differences so far.
    pub looks: Vec<Look>,
    pub kept: bool,
}

/// One style's search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub style: Style,
    /// The current deck, its entries in slot order.
    pub deck: Deck,
    pub rounds: Vec<Round>,
}

/// The whole run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub schema_version: u32,
    pub seed: u64,
    pub settings: Settings,
    /// Who plays the games (`ygo-cli`'s `player_id`); rounds judged by
    /// different players cannot be compared. Empty in older files.
    #[serde(default)]
    pub player: String,
    /// The decks every candidate is judged against, stored so a resumed run
    /// plays the same ones.
    pub gauntlet: Vec<Deck>,
    pub lanes: Vec<Lane>,
}

impl Build {
    /// A new run: each lane starts from its style's deck.
    pub fn new(
        lanes: Vec<(Style, Deck)>,
        gauntlet: Vec<Deck>,
        settings: Settings,
        seed: u64,
    ) -> Result<Self, String> {
        settings.validate()?;
        if lanes.is_empty() || gauntlet.is_empty() {
            return Err("a build needs at least one style and one gauntlet deck".into());
        }
        if settings.look_games as usize * gauntlet.len() < 2 {
            return Err("a look needs at least 2 games to measure their spread".into());
        }
        Ok(Build {
            schema_version: BUILD_SCHEMA_VERSION,
            seed,
            settings,
            player: String::new(),
            gauntlet,
            lanes: lanes
                .into_iter()
                .map(|(style, deck)| Lane {
                    style,
                    deck,
                    rounds: Vec::new(),
                })
                .collect(),
        })
    }

    /// The lane to play next among `among` (every lane when empty): the one
    /// with the fewest rounds, the first on a tie.
    pub fn next_lane(&self, among: &[usize]) -> Option<usize> {
        let all: Vec<usize> = (0..self.lanes.len()).collect();
        let among = if among.is_empty() { &all } else { among };
        among
            .iter()
            .copied()
            .filter(|&i| i < self.lanes.len())
            .min_by_key(|&i| (self.lanes[i].rounds.len(), i))
    }

    /// The seed of one stage of one round: 0 proposes, 1 and 2 race, 3 and
    /// on are the confirmation's looks.
    fn stage_seed(&self, lane: usize, round: usize, stage: u64) -> u64 {
        mix(self.seed ^ mix(((lane as u64) << 40) ^ ((round as u64) << 8) ^ stage))
    }

    /// Plays the next round of `lane`. On an error nothing changes, so a
    /// rerun repeats the round exactly.
    pub fn run_round(
        &mut self,
        lane: usize,
        arena: &dyn Arena,
        bundle: &Bundle,
    ) -> Result<&Round, String> {
        let s = &self.settings;
        let k = self.lanes[lane].rounds.len();
        let current = &self.lanes[lane].deck;
        let style = &self.lanes[lane].style;

        let mut rng = ChaCha8Rng::seed_from_u64(self.stage_seed(lane, k, 0));
        let mut candidates = Vec::new();
        for _ in 0..s.candidates * 4 {
            if candidates.len() == s.candidates {
                break;
            }
            let swaps = 1 + (rng.next_u64() % s.max_swaps as u64) as usize;
            let name = current.name.clone();
            if let Some(m) = mutate(current, name, bundle, Some(style), swaps, &mut rng) {
                candidates.push(m);
            }
        }
        let mut round = Round {
            candidates: candidates.len(),
            swaps: Vec::new(),
            race: Vec::new(),
            looks: Vec::new(),
            kept: false,
        };
        if candidates.len() >= 2 {
            let seeds = [self.stage_seed(lane, k, 1), self.stage_seed(lane, k, 2)];
            let r = race(
                arena,
                &candidates,
                &self.gauntlet,
                s.race,
                s.finalists,
                seeds,
            )?;
            let winner = &candidates[r.best];
            round.race = r.finalists.iter().map(|f| f.1).collect();
            round.swaps = slots(current)
                .into_iter()
                .zip(slots(winner))
                .enumerate()
                .filter(|(_, (out, inn))| out != inn)
                .map(|(slot, (out, inn))| Swap { slot, out, inn })
                .collect();
            let mut diffs = Vec::new();
            for l in 0..s.looks {
                let base = self.stage_seed(lane, k, 3 + l as u64);
                for (j, opponent) in self.gauntlet.iter().enumerate() {
                    let seed = base.wrapping_add(j as u64 * OPPONENT_STRIDE);
                    let new = arena.play_each(winner, opponent, s.look_games, seed)?;
                    let old = arena.play_each(current, opponent, s.look_games, seed)?;
                    diffs.extend(
                        new.iter()
                            .zip(&old)
                            .map(|(n, o)| (f64::from(n.halves) - f64::from(o.halves)) / 2.0),
                    );
                }
                let seen = look(&diffs, s.z);
                round.looks.push(seen);
                match verdict(&seen, l + 1 == s.looks) {
                    Verdict::Keep => {
                        round.kept = true;
                        break;
                    }
                    Verdict::Refuse => break,
                    Verdict::Undecided => {}
                }
            }
            if round.kept {
                let winner = winner.clone();
                self.lanes[lane].deck = winner;
            }
        }
        let rounds = &mut self.lanes[lane].rounds;
        rounds.push(round);
        Ok(rounds.last().expect("just pushed"))
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let build: Build =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if build.schema_version != BUILD_SCHEMA_VERSION {
            return Err(format!(
                "{}: build schema {} (this build reads {BUILD_SCHEMA_VERSION})",
                path.display(),
                build.schema_version
            ));
        }
        Ok(build)
    }

    /// Writes the state to a temporary file first, then renames it, so a
    /// stopped run never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }
}
