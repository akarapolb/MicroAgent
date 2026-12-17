//! 8.4: scores. The same run gives the same score, and a run that would pass a cost limit stops
//! and says so.

mod common;

use common::{agent, purchase, PRICE};
use microagent_evals::{replay, Budget, Recording, Score};

#[test]
fn the_same_run_gives_the_same_score() {
    let (rec, _) = purchase();
    let a = Score::of(7, &rec, PRICE, vec![], vec![]);
    let b = Score::of(7, &purchase().0, PRICE, vec![], vec![]);
    assert_eq!(a, b);
    assert_eq!(a.to_json(), b.to_json());
    // Read back from JSON, and played again without a model: the same.
    let back = Recording::from_json(&rec.to_json()).unwrap();
    assert_eq!(Score::of(7, &back, PRICE, vec![], vec![]), a);
    let again = replay(&rec, &mut agent());
    assert_eq!(Score::of(7, &again.recording, PRICE, vec![], vec![]), a);
}

#[test]
fn what_a_score_counts() {
    let (rec, _) = purchase();
    let s = Score::of(7, &rec, PRICE, vec![], vec![]);
    assert!(s.finished);
    assert_eq!(s.stop, "done");
    // The shop, for the task; the checkout; the order. The card was handed over.
    assert_eq!(s.asks, 3, "{:#?}", rec.lines());
    assert_eq!(s.hand_overs, 1);
    assert_eq!(s.plans, 1);
    assert_eq!(s.calls, 7);
    assert_eq!(s.requests, 9);
    assert!(s.tokens.input > 1000 && s.tokens.output > 50, "{:?}", s.tokens);
    let want = (s.tokens.input as f64 * 10.0 + s.tokens.output as f64 * 30.0) / 1e6;
    assert!((s.cost - want).abs() < 1e-9);
}

#[test]
fn budgets() {
    let b = Budget::center(0.0);
    assert!(b.allows(120.0).is_ok());
    assert!(b.allows(301.0).unwrap_err().contains("300 baht limit for one run"));
    let late = Budget::center(2_900.0);
    assert!(late.allows(150.0).unwrap_err().contains("3000 baht limit for a month"));
    assert_eq!(late.left(50.0), 50.0);
}
