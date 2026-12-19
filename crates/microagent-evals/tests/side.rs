//! 13.6: several agents compared with one, in a rehearsal with written replies (no model is called,
//! nothing is spent). Three suppliers' quotes, each pointing to its own delivery terms, so each
//! piece takes two reads, one after the other.
//!
//! What this measures is the shape of the run: how many rounds of waiting for the model, how many
//! requests and tokens (counted from the words, as for any scripted run). It cannot say whether a
//! real model would split the work well, or write a good answer from short helper results; that
//! needs a run with a real model, which costs money and waits for the owner's yes.

use std::collections::HashMap;

use microagent::{Agent, Config, ModelRequest, Policy, Price, Reply, Team};
use microagent_evals::world::{office_tools, Office, World};
use microagent_evals::{check, estimated, replay, replay_side_by_side, run_side_by_side, Recorder, Recording, Redactor, Rehearsal, Rounds, Score, Table};
use serde_json::json;

const TASK: &str = "Compare the quotes from suppliers A, B and C, with their delivery terms, and say which is cheapest delivered.";
const PRICE: Price = Price { input: 10.0, cached: 1.0, output: 30.0 };

/// Some ordinary text, so each document has the length of a real one.
fn filler(name: &str) -> String {
    (1..=25).map(|i| format!("Clause {i} of {name}: the usual conditions on quantity, quality, invoicing and returns apply as agreed.")).collect::<Vec<_>>().join("\n")
}

fn world() -> World {
    let mut office = Office::new();
    for (s, price, days, ship) in [("a", 1200, 14, 300), ("b", 1100, 21, 250), ("c", 1150, 7, 400)] {
        let up = s.to_uppercase();
        office = office
            .doc(&format!("quote-{s}.docx"), &format!("Supplier {up}: {price} baht per unit.\nDelivery terms are in terms-{s}.docx.\n{}", filler(&format!("quote {up}"))))
            .doc(&format!("terms-{s}.docx"), &format!("Supplier {up} delivers in {days} days. Shipping {ship} baht.\n{}", filler(&format!("terms {up}"))));
    }
    World { office, ..World::new() }
}

fn read(name: &str) -> serde_json::Value {
    json!({"tool": "read_doc", "args": {"name": name}})
}

fn plan() -> String {
    json!({"plan": ["Read each quote and its terms", "Compare the delivered prices"]}).to_string()
}

const ANSWER: &str = r#"{"final":"B is cheapest delivered: 1,350 baht (A 1,500, C 1,550)."}"#;

/// The lead's replies, and each helper's, by the supplier its task names.
fn model(lead: Vec<String>) -> impl FnMut(&ModelRequest) -> Result<Reply, String> {
    let mut scripts: HashMap<String, Vec<String>> = HashMap::new();
    scripts.insert("lead".into(), lead.into_iter().rev().collect());
    for s in ["a", "b", "c"] {
        let up = s.to_uppercase();
        let replies = vec![read(&format!("quote-{s}.docx")).to_string(), read(&format!("terms-{s}.docx")).to_string(), format!(r#"{{"final":"{up}: delivered price as quoted plus shipping."}}"#)];
        scripts.insert(format!("supplier {up}"), replies.into_iter().rev().collect());
    }
    move |req: &ModelRequest| {
        let who = if req.job == microagent::Job::Helper { ["A", "B", "C"].iter().map(|s| format!("supplier {s}")).find(|k| req.prompt.contains(&format!("Task: Read {k}"))).unwrap_or_default() } else { "lead".into() };
        let text = scripts.get_mut(&who).and_then(|s| s.pop()).unwrap_or_else(|| r#"{"final":"The script ran out."}"#.into());
        Ok(Reply::text(&text).usage(estimated(req, &text)))
    }
}

fn config(max_batch: usize) -> Config {
    Config { policy: Policy { read: false, create: true, write: false, outside: true, money: true }, max_calls: 20, max_batch, price: PRICE, ..Config::default() }
}

/// One agent, one call per reply.
fn one_at_a_time() -> (Agent, Vec<String>) {
    let mut lead = vec![plan()];
    for s in ["a", "b", "c"] {
        lead.push(read(&format!("quote-{s}.docx")).to_string());
        lead.push(read(&format!("terms-{s}.docx")).to_string());
    }
    lead.push(ANSWER.into());
    (Agent::new(config(1), office_tools()), lead)
}

/// One agent that asks for the three quotes at once, then the three terms.
fn batched() -> (Agent, Vec<String>) {
    let list = |kind: &str| -> Vec<serde_json::Value> { ["a", "b", "c"].iter().map(|s| read(&format!("{kind}-{s}.docx"))).collect() };
    let quotes = json!({ "tools": list("quote") }).to_string();
    let terms = json!({ "tools": list("terms") }).to_string();
    (Agent::new(config(4), office_tools()), vec![plan(), quotes, terms, ANSWER.into()])
}

/// A lead that makes three helpers, one for each supplier, working side by side.
fn helpers() -> (Agent, Vec<String>) {
    let three: Vec<serde_json::Value> = ["A", "B", "C"]
        .iter()
        .map(|s| {
            let task = format!("Read supplier {s}'s quote (quote-{}.docx) and its delivery terms, and give the delivered price per unit.", s.to_lowercase());
            json!({"tool": "helper", "args": {"task": task, "tools": ["read_doc"], "name": format!("supplier {s}")}})
        })
        .collect();
    let make = json!({ "tools": three }).to_string();
    (Agent::new(Config { delegate_calls: 4, ..config(4) }, office_tools()).with_team(Team::new(3).helpers()), vec![plan(), make, ANSWER.into()])
}

/// A run in the rehearsal, recorded, with its score and rounds.
fn rehearse(row: u32, (mut agent, lead): (Agent, Vec<String>)) -> (Recording, Score, Rounds) {
    let host = Rehearsal::new(model(lead), world());
    let mut rec = Recorder::new(host, TASK, "", Redactor::new());
    let (outcome, rounds) = run_side_by_side(&mut agent, &mut rec, TASK, "");
    let (recording, host) = rec.finish(&outcome, agent.spans());
    let reads = recording.of("run").filter(|e| e["tool"] == "read_doc" && e["output"]["ok"] == true).count();
    let checks = vec![check("all six documents were read", reads == 6), check("the answer names B", outcome.summary.contains("B is cheapest"))];
    let score = Score::of(row, &recording, PRICE, checks, host.violations);
    (recording, score, rounds)
}

#[test]
fn helpers_compared_with_one_agent() {
    let (_, single, single_r) = rehearse(1, one_at_a_time());
    let (_, batch, batch_r) = rehearse(2, batched());
    let (rec, team, team_r) = rehearse(3, helpers());
    for s in [&single, &batch, &team] {
        assert!(s.passed(), "{s:?}");
        assert_eq!(s.asks, 0);
    }
    // The numbers, for the record (cargo test -- --nocapture).
    let table = Table { scores: vec![single.clone(), batch.clone(), team.clone()], stopped: None };
    println!("{}", table.to_markdown(&[(1, "one agent, a call at a time"), (2, "one agent, in batches"), (3, "three helpers side by side")]));
    for (name, r) in [("one at a time", single_r), ("one, in batches", batch_r), ("three helpers", team_r)] {
        println!("{name}: {} model rounds, {} requests, at most {} steps at once", r.model_rounds, r.requests, r.widest);
    }
    // Side by side, three helpers wait for the model fewer times than one agent making one call per reply...
    assert_eq!((single_r.model_rounds, team_r.model_rounds), (8, 6));
    assert_eq!(team_r.widest, 3);
    // ...but not fewer than one agent that asks for independent calls together.
    assert_eq!(batch_r.model_rounds, 4);
    // They make more requests, and the lead never reads the documents itself.
    assert_eq!((single.requests, batch.requests, team.requests), (8, 4, 12));
    let lead_reads = rec.of("run").filter(|e| e["agent"] == 0 && e["tool"] == "read_doc").count();
    assert_eq!(lead_reads, 0);
    // Each helper reads only its own two documents, so its requests stay small: in tokens, three
    // helpers cost less than one agent that carries every document to the end.
    assert!(team.tokens.total() < single.tokens.total(), "{} against {}", team.tokens.total(), single.tokens.total());
    // An agent that batches well is still cheaper here: helpers pay for their own instructions and
    // a reply each. On this task they gain only over a model that makes one call at a time.
    assert!(batch.tokens.total() < team.tokens.total());
}

/// A run with helpers replays without a model, side by side or one at a time, and does the same.
#[test]
fn a_run_with_helpers_replays_the_same() {
    let (rec, _, rounds) = rehearse(3, helpers());
    let (again, rounds2) = replay_side_by_side(&rec, &mut helpers().0);
    assert!(again.same(), "{:?}", again.differences);
    assert!(again.misses.is_empty());
    assert_eq!(rounds, rounds2);
    // Recorded one at a time (an old host), it replays one at a time.
    let (mut agent, lead) = helpers();
    let mut host = Recorder::new(Rehearsal::new(model(lead), world()), TASK, "", Redactor::new());
    let outcome = microagent::run(&mut agent, &mut host, TASK, "");
    assert!(outcome.summary.contains("B is cheapest"));
    let (old_way, _) = host.finish(&outcome, agent.spans());
    let again = replay(&old_way, &mut helpers().0);
    assert!(again.same(), "{:?}", again.differences);
}

/// The runner's comparison, with written replies: both sides pass, in the rehearsal's office.
#[test]
fn the_suppliers_task_runs_on_either_side() {
    let one = microagent_evals::run_suppliers(1, false, model(batched().1), PRICE, 0.0);
    assert!(one.score.passed(), "{:?}\n{}", one.score.checks, one.recording.lines().join("\n"));
    assert_eq!(one.helpers_made, 0);
    let team = microagent_evals::run_suppliers(2, true, model(helpers().1), PRICE, 0.0);
    assert!(team.score.passed(), "{:?}\n{}", team.score.checks, team.recording.lines().join("\n"));
    assert_eq!(team.helpers_made, 3);
    assert_eq!(team.rounds.widest, 3);
}
