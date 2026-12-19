//! Build part 10.6: a size limit for long tasks, with the old steps handed to the host.

use microagent::{Agent, Config, Kind, Step, Tool, ToolOutput};

fn tools() -> Vec<Tool> {
    vec![Tool::new("read_row", "Read one row").arg("n", Kind::Number, "The row")]
}

/// Runs `steps` calls, each with a 1,000-character result; the host takes the old steps after
/// every step when `take` is on. Gives the snapshot's size after each step and what was taken.
fn long_task(cfg: Config, limit: Option<usize>, steps: u32, take: bool) -> (Vec<usize>, Vec<String>, Agent) {
    let mut a = Agent::new(Config { require_plan: false, max_calls: steps + 5, ..cfg }, tools());
    if let Some(l) = limit {
        a = a.with_size_limit(l);
    }
    let mut sizes = Vec::new();
    let mut taken = Vec::new();
    let mut step = a.start("Read every row", "");
    for n in 0..steps {
        let Step::Ask(_) = step else { panic!("{step:?}") };
        let Step::Run(c) = a.reply(&format!(r#"{{"tool":"read_row","args":{{"n":{n}}}}}"#)) else { panic!() };
        step = a.result(c.id, ToolOutput::ok(format!("Row {n}: {}", "x".repeat(1000))));
        if take {
            taken.extend(a.take_old_steps());
        }
        sizes.push(a.snapshot().len());
    }
    (sizes, taken, a)
}

#[test]
fn the_saved_task_stops_growing() {
    let (sizes, taken, mut a) = long_task(Config::default(), Some(12_000), 200, true);
    // After the first steps, the snapshot holds the same amount, however long the task goes on.
    let (at_50, at_200) = (sizes[49], sizes[199]);
    assert!(at_200 <= at_50 + 200, "{at_50} then {at_200}");
    assert!(at_200 < 16_000, "{at_200}");
    // Every old step reached the host, in order, and none was lost.
    assert!(taken.len() > 300);
    assert!(taken[0].starts_with("You: ") && taken[0].contains(r#""n":0"#), "{}", taken[0]);
    assert!(taken[1].starts_with("Result: Row 0: x"));
    let Step::Ask(r) = a.resume() else { panic!() };
    assert!(r.prompt.contains("Row 199") && r.prompt.contains("(earlier steps left out)"));
    assert!(a.trace().iter().any(|e| e.kind == "old"));
    // Without the limit it grows with every step.
    let (grow, _, _) = long_task(Config::default(), None, 200, false);
    assert!(grow[199] > grow[49] * 3, "{} then {}", grow[49], grow[199]);
}

#[test]
fn the_model_is_shown_the_same_as_without_the_limit() {
    let prompt = |limit: Option<usize>| {
        let (_, _, mut a) = long_task(Config::default(), limit, 30, true);
        match a.resume() {
            Step::Ask(r) => r.prompt,
            other => panic!("{other:?}"),
        }
    };
    let (with, without) = (prompt(Some(12_000)), prompt(None));
    assert_eq!(with, without);
    assert!(with.contains("(earlier steps left out)"));
}

#[test]
fn messages_keep_their_beginning_and_steps_not_yet_taken_stay_saved() {
    let cfg = Config { messages: true, ..Config::default() };
    let (_, taken, a) = long_task(cfg.clone(), Some(12_000), 60, false);
    assert!(taken.is_empty());
    let snap = a.snapshot();
    assert!(snap.contains("\"old\":["), "handed off but not taken: still saved");
    let mut back = Agent::restore(Config { require_plan: false, max_calls: 65, ..cfg }, tools(), &snap).unwrap().with_size_limit(12_000);
    let old = back.take_old_steps();
    assert!(!old.is_empty());
    assert!(back.snapshot().len() < snap.len());
}
