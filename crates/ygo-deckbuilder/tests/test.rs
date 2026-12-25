//! The confirmation test keeps only clear gains and refuses the rest.

use ygo_deckbuilder::test::{Verdict, look, verdict};

/// The Pocock constant for 4 looks at 5% (ADR-0002).
const Z: f64 = 2.361;

/// `n` paired differences in {-1, 0, 1}: `up` of them +1, `down` −1.
fn diffs(n: usize, up: usize, down: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            if i < up {
                1.0
            } else if i < up + down {
                -1.0
            } else {
                0.0
            }
        })
        .collect()
}

#[test]
fn a_look_is_the_mean_and_its_bounds() {
    let l = look(&[1.0, 0.0, -1.0, 0.0], Z);
    assert_eq!((l.n, l.mean), (4, 0.0));
    // Sample variance 2/3, standard error sqrt(2/3 / 4).
    let half = Z * (2.0f64 / 3.0 / 4.0).sqrt();
    assert!((l.high - half).abs() < 1e-12 && (l.low + half).abs() < 1e-12);
    let one = look(&[1.0], Z);
    assert!(
        one.low.is_infinite() && one.high.is_infinite(),
        "one difference proves nothing"
    );
}

#[test]
fn a_clear_gain_is_kept_and_a_clear_loss_refused() {
    // 504 games (12 decks × 42), the candidate better by 20 points.
    let gain = look(&diffs(504, 150, 50), Z);
    assert_eq!(verdict(&gain, false), Verdict::Keep);
    let loss = look(&diffs(504, 50, 150), Z);
    assert_eq!(verdict(&loss, false), Verdict::Refuse);
}

#[test]
fn no_gain_waits_then_is_refused_at_the_last_look() {
    let even = look(&diffs(504, 100, 100), Z);
    assert_eq!(verdict(&even, false), Verdict::Undecided);
    assert_eq!(verdict(&even, true), Verdict::Refuse);
}

#[test]
fn the_pocock_bound_is_stricter_than_one_look() {
    // A gain a single 95% interval (1.96) would keep, but 2.361 does not.
    let d = diffs(504, 120, 90);
    assert!(look(&d, 1.96).low > 0.0);
    assert_eq!(verdict(&look(&d, Z), false), Verdict::Undecided);
}
