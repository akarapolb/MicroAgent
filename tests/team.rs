//! Several agents side by side (build part 13): the steps that are ready, places one agent at a
//! time, asks one at a time, stop and saving, helpers, and limits.

mod common;

use std::collections::HashMap;

use microagent::{run, Agent, AgentId, Config, Host, Kind, ModelRequest, Policy, Ready, Risk, Specialist, Step, Stop, Team, Tool, ToolCall, ToolOutput};

/// Two suppliers' prices, looked up by two specialists.
const SPLIT: &str = r#"{"tools":[{"tool":"delegate","args":{"to":"a","task":"Price at supplier A"}},{"tool":"delegate","args":{"to":"b","task":"Price at supplier B"}}]}"#;

fn tools() -> Vec<Tool> {
    vec![Tool::new("lookup", "Look up a price").arg("q", Kind::Text, "What to look up").risk(Risk::Read), Tool::new("note", "Write a note").arg("text", Kind::Text, "The note").risk(Risk::Write)]
}

fn cfg() -> Config {
    Config { require_plan: false, max_batch: 4, max_calls: 20, policy: Policy::TRUSTING, ..Config::default() }
}

fn specialists() -> Vec<Specialist> {
    vec![Specialist::new("a", "Supplier A").tools(&["lookup"]), Specialist::new("b", "Supplier B").tools(&["lookup"]), Specialist::new("c", "Supplier C").tools(&["lookup"])]
}

fn team(at_once: usize) -> Agent {
    Agent::new(cfg(), tools()).with_specialists(specialists()).with_team(Team::new(at_once))
}

/// A model with one script for each agent, by the task in its request.
struct Scripts(HashMap<&'static str, Vec<&'static str>>);

impl Scripts {
    fn new(list: &[(&'static str, &[&'static str])]) -> Scripts {
        Scripts(list.iter().map(|(k, v)| (*k, v.iter().rev().copied().collect())).collect())
    }

    /// The agent a request is for: the specialist whose task it carries, else the lead.
    fn who(req: &ModelRequest) -> &'static str {
        for k in ["supplier A", "supplier B", "supplier C"] {
            if req.prompt.contains(&format!("Price at {k}")) && !req.prompt.contains("Compare") {
                return k;
            }
        }
        "lead"
    }

    fn next(&mut self, req: &ModelRequest) -> String {
        let who = Scripts::who(req);
        self.0.get_mut(who).and_then(|s| s.pop()).unwrap_or(r#"{"final":"The script ran out."}"#).to_owned()
    }
}

/// A host that knows nothing of agents side by side.
struct OldHost {
    model: Scripts,
    ran: Vec<String>,
}

impl Host for OldHost {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        Ok(self.model.next(req))
    }

    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
        let q = call.args["q"].as_str().unwrap_or("");
        self.ran.push(q.to_owned());
        ToolOutput::ok(format!("{q}: {} baht", if q == "A" { 10 } else { 12 }))
    }
}

fn scripts() -> Scripts {
    Scripts::new(&[
        ("lead", &[SPLIT, r#"{"final":"A is cheaper."}"#]),
        ("supplier A", &[r#"{"tool":"lookup","args":{"q":"A"}}"#, r#"{"final":"A costs 10."}"#]),
        ("supplier B", &[r#"{"tool":"lookup","args":{"q":"B"}}"#, r#"{"final":"B costs 12."}"#]),
    ])
}

/// 13.1: the old one-at-a-time way still works: a host that only follows the step it is given
/// finishes the task, and the lead's model gets both results in the order it asked.
#[test]
fn a_host_that_knows_nothing_of_it_still_finishes() {
    let mut host = OldHost { model: scripts(), ran: vec![] };
    let mut agent = team(2);
    let o = run(&mut agent, &mut host, "Compare the two suppliers", "");
    assert_eq!(o.stop, Stop::Done);
    assert_eq!(o.summary, "A is cheaper.");
    assert_eq!(host.ran, vec!["A", "B"]);
    assert_eq!(o.calls, 2, "each delegation counts once for the lead");
    assert!(agent.at_work().is_empty());
    let trace: Vec<&str> = agent.trace().iter().map(|e| e.text.as_str()).collect();
    assert!(trace.contains(&"[a] A costs 10."), "{trace:?}");
    assert!(trace.contains(&"[b] B costs 12."), "{trace:?}");
}

/// The same task without a team: one at a time, and the same answer.
#[test]
fn without_a_team_specialists_work_one_at_a_time_as_before() {
    let mut host = OldHost { model: scripts(), ran: vec![] };
    let mut agent = Agent::new(cfg(), tools()).with_specialists(specialists());
    let o = run(&mut agent, &mut host, "Compare the two suppliers", "");
    assert_eq!(o.summary, "A is cheaper.");
    assert!(agent.team().is_none());
}

/// Answers every ready step, newest agent first, until the task ends; returns how many rounds it
/// took and the most steps ready at once.
fn side_by_side(agent: &mut Agent, model: &mut Scripts, first: Step) -> (microagent::Outcome, usize, usize) {
    let mut rounds = 0;
    let mut widest = 0;
    let mut step = first;
    loop {
        if let Step::Done(o) = step {
            return (o, rounds, widest);
        }
        rounds += 1;
        assert!(rounds < 50, "the task did not end");
        let mut list: Vec<Ready> = agent.ready();
        widest = widest.max(list.len());
        list.reverse();
        for r in list {
            step = match r.step {
                Step::Ask(req) => {
                    agent.focus(r.agent).expect("it is ready");
                    agent.reply(&model.next(&req))
                }
                Step::Run(call) => {
                    let q = call.args["q"].as_str().unwrap_or("").to_owned();
                    agent.result(call.id, ToolOutput::ok(format!("{q}: {} baht", if q == "A" { 10 } else { 12 })))
                }
                Step::Done(o) => Step::Done(o),
                other => panic!("{other:?}"),
            };
        }
    }
}

/// 13.1: both specialists' steps are ready at once, and answering them out of order works:
/// every answer finds its agent.
#[test]
fn every_ready_step_is_listed_and_answered_side_by_side() {
    let mut model = scripts();
    let mut agent = team(2);
    let first = agent.start("Compare the two suppliers", "");
    let first = match first {
        Step::Ask(req) => agent.reply(&model.next(&req)),
        other => panic!("{other:?}"),
    };
    let list = agent.ready();
    assert_eq!(list.len(), 2, "the lead waits; both specialists are ready");
    assert_eq!(list.iter().map(|r| (r.agent, r.name.as_str())).collect::<Vec<_>>(), vec![(AgentId(1), "a"), (AgentId(2), "b")]);
    assert!(list.iter().all(|r| matches!(r.step, Step::Ask(_))));
    assert_eq!(agent.at_work(), vec![(AgentId(1), "a"), (AgentId(2), "b")]);
    let (o, rounds, widest) = side_by_side(&mut agent, &mut model, first);
    assert_eq!(o.summary, "A is cheaper.");
    assert_eq!(widest, 2);
    // Ask, then for both at once: ask, run, ask; then the lead's last ask.
    assert_eq!(rounds, 4);
    // The lead's model sees the results in the order it asked, whatever order they came in.
    let req = agent.trace().iter().map(|e| e.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(req.contains("[b] B costs 12."));
}

/// The results go back to the lead's model in the order of its list.
#[test]
fn results_keep_the_order_of_the_list() {
    let mut model = scripts();
    let mut agent = team(2);
    let mut step = agent.start("Compare the two suppliers", "");
    let mut last = None;
    // B is answered first every time.
    for _ in 0..20 {
        if let Step::Ask(req) = &step {
            if Scripts::who(req) == "lead" && req.prompt.contains("B costs 12") {
                last = Some(req.prompt.clone());
            }
        }
        if matches!(step, Step::Done(_)) {
            break;
        }
        let list = agent.ready();
        let r = list.into_iter().last().unwrap();
        step = match r.step {
            Step::Ask(req) => {
                agent.focus(r.agent).unwrap();
                agent.reply(&model.next(&req))
            }
            Step::Run(call) => agent.result(call.id, ToolOutput::ok(format!("{}: n", call.args["q"]))),
            other => panic!("{other:?}"),
        };
    }
    let prompt = last.expect("the lead was asked with both results");
    let (a, b) = (prompt.find("A costs 10").unwrap(), prompt.find("B costs 12").unwrap());
    assert!(a < b, "A was asked for first, so its result comes first");
}

/// 13.1: at most `at_once` agents work at the same time; the next delegation waits for one to
/// finish.
#[test]
fn no_more_than_at_once_work_at_the_same_time() {
    let mut model = Scripts::new(&[
        ("lead", &[r#"{"tools":[{"tool":"delegate","args":{"to":"a","task":"Price at supplier A"}},{"tool":"delegate","args":{"to":"b","task":"Price at supplier B"}},{"tool":"delegate","args":{"to":"c","task":"Price at supplier C"}}]}"#, r#"{"final":"done"}"#]),
        ("supplier A", &[r#"{"final":"A costs 10."}"#]),
        ("supplier B", &[r#"{"final":"B costs 12."}"#]),
        ("supplier C", &[r#"{"final":"C costs 9."}"#]),
    ]);
    let mut agent = team(2);
    let first = agent.start("Compare the three suppliers", "");
    let first = match first {
        Step::Ask(req) => agent.reply(&model.next(&req)),
        other => panic!("{other:?}"),
    };
    assert_eq!(agent.at_work().len(), 2, "C waits for a free place");
    let (o, _, widest) = side_by_side(&mut agent, &mut model, first);
    assert_eq!(o.stop, Stop::Done);
    assert_eq!(widest, 2);
    assert!(agent.trace().iter().any(|e| e.text == "[c] C costs 9."));
}

/// Focusing an agent with no ready step is an error, and changes nothing.
#[test]
fn focus_needs_a_ready_agent() {
    let mut model = scripts();
    let mut agent = team(2);
    let first = agent.start("Compare the two suppliers", "");
    let Step::Ask(req) = first else { panic!() };
    agent.reply(&model.next(&req));
    let before = agent.revision();
    assert!(agent.focus(AgentId(7)).is_err());
    assert!(agent.focus(AgentId(0)).is_err(), "the lead is waiting");
    assert_eq!(agent.revision(), before);
    match agent.focus(AgentId(2)).unwrap() {
        Step::Ask(req) => assert_eq!(Scripts::who(&req), "supplier B"),
        other => panic!("{other:?}"),
    }
}

/// The JSON form: the ready steps as a list, and a reply that names its agent.
#[test]
fn ready_steps_and_answers_in_json() {
    let mut model = scripts();
    let mut agent = team(2);
    let Step::Ask(req) = agent.start("Compare the two suppliers", "") else { panic!() };
    agent.reply(&model.next(&req));
    let list: serde_json::Value = serde_json::from_str(&agent.ready_json()).unwrap();
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[1]["step"].as_str(), list[1]["agent"].as_u64(), list[1]["name"].as_str()), (Some("ask"), Some(2), Some("b")));
    let reply = serde_json::json!({"do": "reply", "agent": 2, "text": r#"{"tool":"lookup","args":{"q":"B"}}"#}).to_string();
    match agent.apply_json(&reply).unwrap() {
        Step::Run(call) => assert_eq!((call.agent, call.args["q"].as_str()), (AgentId(2), Some("B"))),
        other => panic!("{other:?}"),
    }
    let wrong = serde_json::json!({"do": "reply", "agent": 9, "text": "{}"}).to_string();
    assert!(agent.apply_json(&wrong).is_err());
}
