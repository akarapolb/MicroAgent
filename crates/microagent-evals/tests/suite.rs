//! 8.5: the suite. Every task three times within the cost limits, as a table; a run that would pass
//! a limit stops before it does, and says so.

mod common;

use common::PRICE;
use microagent::Price;
use microagent_evals::{run_suite, run_task, tasks, Budget, Scripted};

#[test]
fn a_run_that_would_pass_the_limit_stops_and_says_so() {
    // A price at which each request costs tens of baht: the run limit is reached within the ten.
    let dear = Price { input: 4_000.0, cached: 4_000.0, output: 4_000.0 };
    let all = tasks::all();
    let table = run_suite(&all, 3, |t, _| Scripted::new(&t.script), dear, Budget::center(0.0), |_, _, _| {});
    let why = table.stopped.clone().expect("it stopped");
    assert!(why.contains("300 baht limit for one run"), "{why}");
    assert!(table.spent() <= 300.0 + 1e-6, "{}", table.spent());
    assert!(table.scores.len() < 10, "it stopped within the first round");
    // Near the end of the month, the month's limit is the one that stops it.
    let table = run_suite(&all, 3, |t, _| Scripted::new(&t.script), dear, Budget::center(2_950.0), |_, _, _| {});
    assert!(table.stopped.unwrap().contains("3000 baht limit for a month"));
    // So near the limit that not even one task fits: it stops before it starts.
    let table = run_suite(&all, 3, |t, _| Scripted::new(&t.script), dear, Budget::center(2_990.0), |_, _, _| {});
    assert!(table.scores.is_empty());
    assert!(table.stopped.unwrap().starts_with("round 1 stopped before task 1: it could pass the 3000 baht limit for a month"));
}

#[test]
fn a_table_of_three_rounds() {
    let all = tasks::all();
    let mut kept = 0;
    let table = run_suite(&all, 3, |t, _| Scripted::new(&t.script), PRICE, Budget::center(0.0), |_, _, _| kept += 1);
    assert_eq!(table.scores.len(), 30);
    assert_eq!(kept, 30);
    assert!(table.stopped.is_none());
    let names: Vec<(u32, &str)> = all.iter().map(|t| (t.id, t.name)).collect();
    let md = table.to_markdown(&names);
    assert!(md.contains("| 1 | Budget shares | 3/3 | 3/3 | 0.0 |"), "{md}");
    assert!(md.contains("| 5 | BC purchase invoice | 3/3 |"), "{md}");
    // Written down replies give the same numbers every round.
    for t in &all {
        let runs: Vec<_> = table.scores.iter().filter(|s| s.task == t.id).collect();
        assert!(runs.windows(2).all(|w| w[0] == w[1]), "task {}", t.id);
    }
    let one = run_task(&all[0], Scripted::new(&all[0].script), PRICE, 0.0);
    assert_eq!(one.score, table.scores[0]);
}
