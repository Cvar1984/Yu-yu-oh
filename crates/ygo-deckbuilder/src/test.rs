//! The confirmation test (ADR-0002): paired game differences, looked at a
//! few times with one constant bound for every look (Pocock), so the chance
//! of keeping a deck that is no better stays at the chosen level overall.

/// What a look decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The candidate is better: its lower bound is above 0.
    Keep,
    /// The candidate is worse (its upper bound is below 0), or still
    /// undecided at the last look.
    Refuse,
    /// Play the next look.
    Undecided,
}

/// The mean of the differences so far and its interval.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub n: usize,
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

/// The mean of `diffs` and the interval `mean ± z × standard error`.
/// With fewer than 2 differences the interval is unbounded.
pub fn look(diffs: &[f64], z: f64) -> Look {
    let n = diffs.len();
    let mean = if n == 0 {
        0.0
    } else {
        diffs.iter().sum::<f64>() / n as f64
    };
    if n < 2 {
        return Look {
            n,
            mean,
            low: f64::NEG_INFINITY,
            high: f64::INFINITY,
        };
    }
    let var = diffs.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
    let half = z * (var / n as f64).sqrt();
    Look {
        n,
        mean,
        low: mean - half,
        high: mean + half,
    }
}

/// Keep past 0, refuse below it; at the last look undecided means refuse.
pub fn verdict(look: &Look, last: bool) -> Verdict {
    if look.low > 0.0 {
        Verdict::Keep
    } else if look.high < 0.0 || last {
        Verdict::Refuse
    } else {
        Verdict::Undecided
    }
}
