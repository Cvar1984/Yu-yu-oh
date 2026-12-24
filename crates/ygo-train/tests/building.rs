//! The network learns to build: shown one good and one bad deck, it picks
//! the good deck's cards and forecasts both.

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use ygo_ai::neural::{Net, cpu};
use ygo_data::{Collection, OwnedCard};
use ygo_deckbuilder::build::{build, forecast};
use ygo_deckbuilder::pool::Pool;
use ygo_engine::testing::{bundle, root, sample_deck, shared_from};
use ygo_train::building::{propose, samples};
use ygo_train::imitation::{Options, train_on};

/// Save A's tuned deck and the control deck, and only their cards, so the
/// test is quick.
#[test]
fn the_network_learns_a_good_deck_and_a_forecast() {
    let b = bundle();
    let good = sample_deck("save_a_tuned_40.json").main;
    let bad = sample_deck("save_a_control_no_tribute_40.json").main;
    let mut owned = Collection::load(&root().join("data/collection.json")).unwrap();
    owned
        .cards
        .retain(|c: &OwnedCard| good.contains(&c.id) || bad.contains(&c.id));
    let pool = Pool::new(&b, shared_from(ygo_cards::registry()), Some(&owned));
    // The policy target of a part is what is missing from it.
    for s in &samples(&pool, &good, 0.8, true, 5, 1)[1..] {
        assert!((s.policy.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(s.policy.len(), s.encoded.action_count());
        assert_eq!(s.value, 0.6);
    }
    let decks = [(&good, 0.8, true), (&bad, 0.2, false)];
    let opts = Options {
        epochs: 25,
        batch: 9,
        holdout: 0,
        pool: 18,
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
    let seed = std::cell::Cell::new(0);
    let net = train_on(
        Net::new(&cpu()),
        decks.len(),
        &|i| {
            seed.set(seed.get() + 1);
            let (main, score, teach) = decks[i];
            Ok(samples(&pool, main, score, teach, 8, seed.get()))
        },
        &opts,
        &mut |_| {},
    )
    .unwrap();
    let mut rng = ChaCha8Rng::seed_from_u64(1);
    let built = build(&net, &cpu(), &pool, &[], 0.0, &mut rng).unwrap();
    let kept = shared_cards(&built);
    assert!(kept >= 32, "only {kept} cards of the good deck");
    let (g, w) = (
        forecast(&net, &cpu(), &pool, &good),
        forecast(&net, &cpu(), &pool, &bad),
    );
    assert!((g - 0.8).abs() < 0.15 && (w - 0.2).abs() < 0.15, "{g} {w}");
    // A proposal is a full deck near a good one or a new one.
    let next = propose(
        &net,
        &cpu(),
        &pool,
        std::slice::from_ref(&good),
        1.0,
        &mut rng,
    )
    .unwrap();
    assert_eq!(next.len(), 40);
}
