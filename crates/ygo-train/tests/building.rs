//! The network learns to build: shown one good and one bad deck, it picks
//! the good deck's cards and forecasts both.

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_ai::neural::{Judge, Net, cpu};
use ygo_deckbuilder::picks::build::{build, forecast};
use ygo_deckbuilder::picks::pool::Pool;
use ygo_deckbuilder::picks::score::Score;
use ygo_engine::testing::{bundle, sample_deck, shared_from, three_copies};
use ygo_train::building::{Archive, propose, samples};
use ygo_train::imitation::{Options, Picks, train_on};

/// The owner's two decks, and only their cards, so the test is quick.
#[test]
fn the_network_learns_a_good_deck_and_a_forecast() {
    let b = bundle();
    let good = sample_deck("owner_slot3_40.json").main;
    let bad = sample_deck("owner_exodia_40.json").main;
    let mut owned = three_copies(|c| good.contains(&c) || bad.contains(&c));
    for c in &mut owned.cards {
        let copies = |main: &[_]| main.iter().filter(|&&m| m == c.id).count();
        c.copies = copies(&good).max(copies(&bad));
    }
    let pool = Pool::new(&b, shared_from(ygo_cards::registry()), Some(&owned));
    // The policy target of a part is what is missing from it.
    for s in &samples(&pool, &good, 0.8, true, 5, 1)[1..] {
        assert!((s.policy.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(s.policy.len(), s.decision.action_count());
        assert_eq!(s.value, 0.6);
    }
    let decks = [(&good, 0.8, true), (&bad, 0.2, false)];
    let opts = Options {
        epochs: 25,
        pick_batch: 9,
        holdout: 0,
        learning_rate: 1e-3,
        ..Options::default()
    };
    let shared_cards = |main: &[_]| {
        let mut left = good.clone();
        main.iter()
            .filter(|c| {
                left.iter()
                    .position(|g| g == *c)
                    .map(|i| left.swap_remove(i))
                    .is_some()
            })
            .count()
    };
    // No games: the picks alone, in their own batches.
    let picks = Picks {
        decks: decks.len(),
        samples_of: &|i, seed| {
            let (main, score, teach) = decks[i];
            samples(&pool, main, score, teach, 8, seed)
        },
    };
    let net = train_on(
        Net::new(&cpu()),
        0,
        &|_| unreachable!("no games"),
        Some(&picks),
        &pool.shared,
        &opts,
        &mut |e| assert!(e.epoch == 0 || e.samples == 18, "{e:?}"),
    )
    .unwrap();
    let mut rng = ChaCha8Rng::seed_from_u64(1);
    let mut judge = Judge::from(&net);
    let built = build(&mut judge, &pool, &[], 0.0, &mut rng).unwrap();
    let kept = shared_cards(&built);
    assert!(kept >= 32, "only {kept} cards of the good deck");
    let (g, w) = (
        forecast(&mut judge, &pool, &good),
        forecast(&mut judge, &pool, &bad),
    );
    assert!((g - 0.8).abs() < 0.15 && (w - 0.2).abs() < 0.15, "{g} {w}");
    // A proposal is a full deck near a good one or a new one.
    let mut archive = Archive::new(1);
    let points = |half_points| Score {
        against: vec![[(half_points, 10); 2]],
    };
    archive.add(bad.clone(), points(4));
    archive.add(good.clone(), points(16));
    assert!(archive.contains(&good) && archive.good().len() == 1);
    assert_eq!(archive.good()[0].score.mean(), 0.8, "best first");
    let next = propose(&mut judge, &pool, archive.good(), 1.0, &mut rng).unwrap();
    assert_eq!(next.len(), 40);
}
