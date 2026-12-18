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

// ---------------------------------------------------------------- 13.2: one place, one agent

mod form {
    use super::*;
    use crate::common::shop::{Browser, Shop};
    use microagent::{Answer, Level, Rules};

    pub const CART: &str = "https://shop.test/cart";

    pub fn agent(at_once: usize) -> Agent {
        let fillers = vec![
            Specialist::new("a", "Fills forms").tools(&["browser_open", "browser_read", "browser_type", "browser_click"]),
            Specialist::new("b", "Fills forms").tools(&["browser_open", "browser_read", "browser_type", "browser_click"]),
        ];
        Agent::new(Config { require_plan: false, max_batch: 4, ..Config::default() }, vec![])
            .with_specialists(fillers)
            .with_extensions(vec![Box::new(Browser::new())], Rules::default().act(Level::Free), vec![])
            .unwrap()
            .with_team(Team::new(at_once))
    }

    pub fn both() -> String {
        format!(r#"{{"tools":[{{"tool":"delegate","args":{{"to":"a","task":"Type 1 Road into the address at {CART}"}}}},{{"tool":"delegate","args":{{"to":"b","task":"Type 2 Road into the address at {CART}"}}}}]}}"#)
    }

    /// One step of one agent: the model's next line, the shop's answer, or the facts. Returns the
    /// step that came back.
    pub fn one(agent: &mut Agent, who: AgentId, shop: &mut Shop, script: &mut Vec<&str>) -> Step {
        let step = agent.focus(who).expect("it has a ready step");
        match step {
            Step::Ask(_) => agent.reply(script.remove(0)),
            Step::Run(call) => {
                let out = shop.run(&call);
                agent.result(call.id, out)
            }
            Step::Inspect(s) => agent.facts(s.id, shop.inspect(&s.args)).unwrap(),
            Step::Approve(a) => agent.decide(a.id, Answer::Task).unwrap(),
            other => other,
        }
    }

    pub fn result_of(agent: &Agent, name: &str, starts: &str) -> bool {
        agent.trace().iter().any(|e| e.text.starts_with(&format!("[{name}] {starts}")))
    }
}

/// 13.2: two agents, one form. The first to change the page has it; the other may look but not
/// type or open there, until the first is done.
#[test]
fn two_agents_one_form() {
    use common::shop::Shop;
    let mut shop = Shop::new();
    let mut agent = form::agent(2);
    let mut lead = vec![form::both().leak() as &str, r#"{"final":"done"}"#];
    let open = r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#;
    let mut a = vec![open, r#"{"tool":"browser_type","args":{"ref":"e3","text":"1 Road"}}"#, r#"{"final":"Typed 1 Road."}"#];
    let mut b = vec![open, r#"{"tool":"browser_read","args":{}}"#, open, r#"{"final":"Opened it after a."}"#];
    let Step::Ask(_) = agent.start("Fill the form at https://shop.test/cart", "") else { panic!() };
    agent.reply(lead.remove(0));
    let (ida, idb) = (AgentId(1), AgentId(2));
    // a opens the cart (the person says yes for this task): it changes the page, so the shop is a's.
    let ran = |agent: &mut Agent, who| matches!(agent.focus(who), Ok(Step::Run(_)));
    while !ran(&mut agent, ida) {
        form::one(&mut agent, ida, &mut shop, &mut a);
    }
    form::one(&mut agent, ida, &mut shop, &mut a);
    // b tries to open the same place: refused before anyone is asked, and told why.
    form::one(&mut agent, idb, &mut shop, &mut b);
    assert!(form::result_of(&agent, "b", "Not done: the agent a is changing https://shop.test now"), "{:#?}", agent.trace());
    // Looking is allowed.
    form::one(&mut agent, idb, &mut shop, &mut b);
    assert!(matches!(agent.focus(idb).unwrap(), Step::Run(ref c) if c.name == "browser_read"));
    form::one(&mut agent, idb, &mut shop, &mut b);
    // a types and finishes; the place is free again.
    for _ in 0..8 {
        if !agent.at_work().iter().any(|(id, _)| *id == ida) {
            break;
        }
        form::one(&mut agent, ida, &mut shop, &mut a);
    }
    assert!(form::result_of(&agent, "a", "Typed 1 Road."), "{:#?}", agent.trace());
    assert_eq!(shop.typed, vec![("e3".to_string(), "1 Road".to_string())], "only a typed");
    form::one(&mut agent, idb, &mut shop, &mut b);
    match agent.focus(idb).unwrap() {
        Step::Run(c) => assert_eq!(c.name, "browser_open", "b may change the page now, under the yes for this task"),
        other => panic!("{other:?}"),
    }
}

/// Without a team, a specialist and the lead are never at work together, so nothing is claimed.
#[test]
fn one_at_a_time_nothing_is_claimed() {
    use common::shop::{Browser, Shop};
    use microagent::{Level, Rules};
    let mut shop = Shop::new();
    let fillers = vec![Specialist::new("a", "Fills forms").tools(&["browser_open", "browser_read"])];
    let mut agent = Agent::new(Config { require_plan: false, ..Config::default() }, vec![])
        .with_specialists(fillers)
        .with_extensions(vec![Box::new(Browser::new())], Rules::default().act(Level::Free), vec![])
        .unwrap();
    let mut model = common::shop::Model::new(&[
        r#"{"tool":"delegate","args":{"to":"a","task":"Open https://shop.test/cart"}}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"final":"Opened."}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"final":"done"}"#,
    ]);
    let mut step = agent.start("Open https://shop.test/cart twice", "");
    for _ in 0..4 {
        step = match common::shop::go(&mut agent, step, &mut shop, &mut model) {
            Step::Approve(q) => agent.decide(q.id, microagent::Answer::Task).unwrap(),
            other => other,
        };
    }
    assert!(matches!(step, Step::Done(_)), "{step:?}");
    assert_eq!(shop.opened.len(), 2);
}

// ---------------------------------------------------------------- 13.3: asks one at a time

/// 13.3: two asks at once. The person sees one, naming its agent; the other waits until it is
/// answered, and cannot be answered before.
#[test]
fn two_asks_at_once_come_one_at_a_time() {
    use common::shop::Shop;
    use microagent::Answer;
    let mut shop = Shop::new();
    let mut agent = form::agent(2);
    let Step::Ask(_) = agent.start("Fill the form at https://shop.test/cart and https://books.test/", "") else { panic!() };
    agent.reply(r#"{"tools":[{"tool":"delegate","args":{"to":"a","task":"Open https://shop.test/cart"}},{"tool":"delegate","args":{"to":"b","task":"Open https://books.test/"}}]}"#);
    // Both models ask to open their page; each open needs a yes.
    agent.focus(AgentId(1)).unwrap();
    agent.reply(r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#);
    agent.focus(AgentId(2)).unwrap();
    let step = agent.reply(r#"{"tool":"browser_open","args":{"url":"https://books.test/"}}"#);
    let first = match step {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    assert_eq!(first.agent, AgentId(1), "the ask shown first stays shown");
    assert_eq!(agent.agent_name(first.agent), Some("a"));
    let list = agent.ready();
    let asks: Vec<&Ready> = list.iter().filter(|r| matches!(r.step, Step::Approve(_))).collect();
    assert_eq!(asks.len(), 1, "one ask at a time: {list:?}");
    assert_eq!((asks[0].agent, asks[0].name.as_str()), (AgentId(1), "a"));
    assert!(agent.focus(AgentId(2)).is_err(), "b's ask waits");
    // The waiting ask cannot be answered by its number.
    let snap: serde_json::Value = serde_json::from_str(&agent.ready_json()).unwrap();
    assert_eq!(snap.as_array().unwrap().len(), 1);
    let second_id = first.id + 2;
    assert!(agent.decide(second_id, Answer::Once).is_err());
    // Once a's is answered, b's comes, with its name.
    let step = agent.decide(first.id, Answer::Once).unwrap();
    assert!(matches!(step, Step::Run(ref c) if c.agent == AgentId(1)), "{step:?}");
    let list = agent.ready();
    let next = list.iter().find_map(|r| if let Step::Approve(q) = &r.step { Some((q.clone(), r.name.clone())) } else { None }).expect("b's ask is shown now");
    assert_eq!((next.0.agent, next.1.as_str()), (AgentId(2), "b"));
    assert_eq!(next.0.id, second_id);
    assert!(next.0.judged.judgement.title.contains("books.test"));
    let Step::Run(open) = agent.focus(AgentId(1)).unwrap() else { panic!("a opens its page") };
    let out = shop.run(&open);
    agent.result(open.id, out);
    assert!(agent.decide(next.0.id, Answer::No).is_ok());
}

/// A question from an agent at work says whose it is.
#[test]
fn a_question_names_its_agent() {
    let askers = vec![Specialist::new("a", "Supplier A").tools(&["lookup", "ask_user"]), Specialist::new("b", "Supplier B").tools(&["lookup", "ask_user"])];
    let mut agent = Agent::new(cfg(), tools()).with_questions().with_specialists(askers).with_team(Team::new(2));
    let Step::Ask(_) = agent.start("Compare the two suppliers", "") else { panic!() };
    agent.reply(SPLIT);
    agent.focus(AgentId(2)).unwrap();
    let step = agent.reply(r#"{"tool":"ask_user","args":{"question":"Which size?"}}"#);
    assert_eq!(step, Step::Question("b asks: Which size?".into()));
    let step = agent.answer("Large");
    assert!(matches!(step, Step::Ask(_)));
    assert_eq!(agent.agent_name(AgentId(2)), Some("b"));
}

// ---------------------------------------------------------------- 13.4: stop and saving

mod three {
    use super::*;
    use crate::common::shop::Browser;
    use microagent::{Level, Reopen, Rules};

    pub fn readers() -> Vec<Specialist> {
        ["a", "b", "c"].iter().map(|n| Specialist::new(n, "Reads the shop").tools(&["browser_open", "browser_read", "browser_click"])).collect()
    }

    pub fn agent() -> Agent {
        Agent::new(Config { require_plan: false, max_batch: 4, ..Config::default() }, vec![])
            .with_specialists(readers())
            .with_extensions(vec![Box::new(Browser::new())], Rules::default().act(Level::Free), vec![])
            .unwrap()
            .with_team(Team::new(3))
    }

    pub fn reopen() -> Reopen {
        Reopen::new(vec![Box::new(Browser::new())]).rules(Rules::default().act(Level::Free)).specialists(readers()).sealed(true)
    }

    /// The lead hands three pieces out, and each agent asks to read its page: three calls handed
    /// to the host at once.
    pub fn three_under_way() -> (Agent, Vec<ToolCall>) {
        let mut agent = agent();
        let Step::Ask(_) = agent.start("Read the shop three times", "") else { panic!() };
        agent.reply(r#"{"tools":[{"tool":"delegate","args":{"to":"a","task":"Read the page"}},{"tool":"delegate","args":{"to":"b","task":"Read the page"}},{"tool":"delegate","args":{"to":"c","task":"Read the page"}}]}"#);
        for id in 1..=3 {
            agent.focus(AgentId(id)).unwrap();
            agent.reply(r#"{"tool":"browser_read","args":{}}"#);
        }
        let runs: Vec<ToolCall> = agent.ready().into_iter().map(|r| if let Step::Run(c) = r.step { c } else { panic!("{:?}", r.step) }).collect();
        assert_eq!(runs.len(), 3);
        (agent, runs)
    }
}

/// 13.4: Stop with three at work. Nothing more starts, the task ends at once, and every call that
/// was handed over is listed as one that may have happened. A late result or yes does nothing.
#[test]
fn stop_with_three_at_work() {
    use microagent::Ended;
    let (mut agent, runs) = three::three_under_way();
    let o = match agent.stop() {
        Step::Done(o) => o,
        other => panic!("{other:?}"),
    };
    assert_eq!(o.stop, Stop::Stopped);
    assert!(agent.at_work().is_empty());
    assert!(agent.ready().iter().all(|r| matches!(r.step, Step::Done(_))));
    let all = agent.unsettled();
    assert_eq!(all.iter().map(|c| c.id).collect::<Vec<_>>(), runs.iter().map(|c| c.id).collect::<Vec<_>>());
    assert_eq!(o.unsettled.as_ref().map(|c| c.id), Some(runs[0].id));
    // A late result is not taken as the task's: the task stays stopped.
    let step = agent.result(runs[1].id, ToolOutput::ok("late"));
    assert!(matches!(step, Step::Done(_)));
    // Saved and opened, the three are still unsettled.
    let snap = agent.snapshot();
    let mut b = Agent::open(Config::default(), vec![], &snap, three::reopen().team(Team::new(3))).unwrap();
    assert_eq!(b.unsettled().len(), 3);
    // Each is settled by its number; the next comes into the outcome.
    let step = b.settle(runs[0].id, Ended::Unknown).unwrap();
    match step {
        Step::Done(o) => assert_eq!(o.unsettled.map(|c| c.id), Some(runs[1].id)),
        other => panic!("{other:?}"),
    }
    b.settle(runs[2].id, Ended::Done).unwrap();
    b.settle(runs[1].id, Ended::NotDone).unwrap();
    assert!(b.unsettled().is_empty());
    assert!(b.settle(runs[1].id, Ended::Done).is_err());
}

/// 13.4: a task saved with three agents under way opens with all three, and their calls come back
/// as checks, never as a second run. Then it finishes.
#[test]
fn opened_with_three_under_way() {
    use microagent::Ended;
    let (agent, runs) = three::three_under_way();
    let snap = agent.snapshot();
    let v: serde_json::Value = serde_json::from_str(&snap).unwrap();
    assert_eq!(v["needs"], serde_json::json!(["extensions", "team"]));
    assert_eq!(v["team"].as_array().unwrap().len(), 3);
    assert!(v["team"][0]["agent"].get("data").is_none(), "the shared things are saved once, with the lead");
    // A host that does not give the team settings cannot open it, nor can the old restore.
    assert!(Agent::open(Config::default(), vec![], &snap, three::reopen()).is_err());
    assert!(Agent::restore(Config::default(), vec![], &snap).is_err());
    let mut b = Agent::open(Config::default(), vec![], &snap, three::reopen().team(Team::new(3))).expect("opens");
    assert_eq!(b.at_work().iter().map(|(_, n)| *n).collect::<Vec<_>>(), vec!["a", "b", "c"]);
    let checks: Vec<ToolCall> = b.ready().into_iter().map(|r| if let Step::Check(c) = r.step { c } else { panic!("{:?}", r.step) }).collect();
    assert_eq!(checks.iter().map(|c| (c.id, c.agent)).collect::<Vec<_>>(), runs.iter().map(|c| (c.id, c.agent)).collect::<Vec<_>>());
    for c in &checks {
        b.settle(c.id, Ended::Done).unwrap();
    }
    for id in 1..=3 {
        b.focus(AgentId(id)).unwrap();
        b.reply(r#"{"final":"Read it."}"#);
    }
    let step = b.resume();
    assert!(matches!(step, Step::Ask(_)), "the lead goes on once all three are done: {step:?}");
    match b.reply(r#"{"final":"All three read."}"#) {
        Step::Done(o) => assert_eq!(o.stop, Stop::Done),
        other => panic!("{other:?}"),
    }
    // Opened again from the same snapshot, an old revision is refused.
    assert!(Agent::open(Config::default(), vec![], &snap, three::reopen().team(Team::new(3)).latest(b.revision())).is_err());
}

/// An unbroken seal is not needed: opened without it, the agents at work are opened too, with
/// every page counted as outside and private.
#[test]
fn opened_without_the_seal_the_agents_are_careful_too() {
    let (agent, _) = three::three_under_way();
    let snap = agent.snapshot();
    let mut b = Agent::open(Config::default(), vec![], &snap, three::reopen().sealed(false).team(Team::new(3))).expect("opens");
    assert_eq!(b.at_work().len(), 3);
    assert!(b.ready().iter().all(|r| matches!(r.step, Step::Check(_))));
}

/// What the person says while agents work reaches each of them.
#[test]
fn the_persons_words_reach_every_agent_at_work() {
    let (mut agent, runs) = three::three_under_way();
    assert!(agent.steer("Only the first page"));
    for c in &runs {
        agent.result(c.id, ToolOutput::ok("A page."));
    }
    let asks: Vec<String> = agent.ready().into_iter().filter_map(|r| if let Step::Ask(req) = r.step { Some(req.prompt) } else { None }).collect();
    assert_eq!(asks.len(), 3);
    assert!(asks.iter().all(|p| p.contains("Only the first page")), "{asks:?}");
}

// ---------------------------------------------------------------- 13.5: helpers the model makes

fn with_helpers(at_once: usize) -> Agent {
    Agent::new(Config { delegate_calls: 4, ..cfg() }, tools()).with_team(Team::new(at_once).helpers())
}

/// 13.5: the model makes two helpers, one for each supplier, each with the lookup tool only. They
/// work side by side and report back.
#[test]
fn the_model_makes_helpers_with_some_of_its_own_tools() {
    let mut agent = with_helpers(2);
    let Step::Ask(req) = agent.start("Compare the two suppliers", "") else { panic!() };
    assert!(req.system.contains("\"helper\""), "the lead may make helpers");
    agent.reply(r#"{"tools":[{"tool":"helper","args":{"task":"Price at supplier A","tools":["lookup"],"name":"A"}},{"tool":"helper","args":{"task":"Price at supplier B","tools":["lookup"]}}]}"#);
    assert_eq!(agent.at_work(), vec![(AgentId(1), "A"), (AgentId(2), "helper 2")]);
    let list = agent.ready();
    let Step::Ask(req) = &list[0].step else { panic!() };
    assert_eq!(req.job, microagent::Job::Helper);
    assert!(req.system.contains("\"lookup\""), "it has the tool it asked for");
    assert!(!req.system.contains("\"note\""), "and none it did not");
    assert!(!req.system.contains("\"helper\""), "a helper cannot make helpers");
    // A helper cannot call a tool it was not given.
    agent.focus(AgentId(1)).unwrap();
    let step = agent.reply(r#"{"tool":"note","args":{"text":"x"}}"#);
    assert!(matches!(step, Step::Ask(ref r) if r.prompt.contains("there is no tool called note")), "{step:?}");
    agent.focus(AgentId(1)).unwrap();
    agent.reply(r#"{"final":"A costs 10."}"#);
    agent.focus(AgentId(2)).unwrap();
    let step = agent.reply(r#"{"final":"B costs 12."}"#);
    let Step::Ask(req) = step else { panic!("{step:?}") };
    assert!(req.prompt.contains("A costs 10.") && req.prompt.contains("B costs 12."));
    assert!(agent.trace().iter().any(|e| e.kind == "helper" && e.text == "A is agent 1"));
}

/// 13.5: a helper that asks for more than the lead has is refused, and the model is told what it
/// may have. So is one that asks to hand work on or to make helpers itself.
#[test]
fn a_helper_that_asks_for_more_is_refused() {
    for more in ["send_money", "delegate", "helper", "remember"] {
        let mut agent = with_helpers(2).with_memory(vec![]);
        let Step::Ask(_) = agent.start("Compare the two suppliers", "") else { panic!() };
        let ask = format!(r#"{{"tool":"helper","args":{{"task":"Price at supplier A","tools":["lookup","{more}"]}}}}"#);
        let step = agent.reply(&ask);
        let Step::Ask(req) = step else { panic!("{step:?}") };
        assert!(req.prompt.contains(&format!("Not done: a helper may have only the lead's own tools, never more, and {more} is not one it may have. It may have: lookup, note")), "{more}: {}", req.prompt);
        assert!(agent.at_work().is_empty());
        assert!(agent.trace().iter().any(|e| e.kind == "refused"), "{more}");
    }
}

/// A tool the lead model may not use is not the lead's own: a helper cannot have it either.
#[test]
fn a_helper_gets_nothing_the_lead_model_may_not_use() {
    let mut agent = with_helpers(2).lead_tools(&["lookup"]);
    let Step::Ask(_) = agent.start("Compare", "") else { panic!() };
    let step = agent.reply(r#"{"tool":"helper","args":{"task":"Write it down","tools":["note"]}}"#);
    let Step::Ask(req) = step else { panic!("{step:?}") };
    assert!(req.prompt.contains("note is not one it may have. It may have: lookup"), "{}", req.prompt);
}

/// A helper works under the lead's policy: a change still needs the person's yes.
#[test]
fn a_helper_has_the_leads_policy_never_looser() {
    let mut agent = Agent::new(Config { policy: Policy::default(), ..cfg() }, tools()).with_team(Team::new(1).helpers());
    let Step::Ask(_) = agent.start("Note the prices", "") else { panic!() };
    agent.reply(r#"{"tool":"helper","args":{"task":"Write a note","tools":["note"]}}"#);
    let step = agent.reply(r#"{"tool":"note","args":{"text":"A is cheaper"}}"#);
    match step {
        Step::Run(c) => assert!(c.ask, "the lead's policy asks before writing"),
        other => panic!("{other:?}"),
    }
}

/// Without helpers turned on there is no helper tool.
#[test]
fn helpers_are_off_unless_the_host_turns_them_on() {
    let mut agent = team(2);
    let Step::Ask(req) = agent.start("Compare", "") else { panic!() };
    assert!(!req.system.contains("\"helper\""));
    let step = agent.reply(r#"{"tool":"helper","args":{"task":"x","tools":[]}}"#);
    assert!(matches!(step, Step::Ask(ref r) if r.prompt.contains("there is no tool called helper")));
}

/// A helper's result is short: its long reading stays out of the lead's history.
#[test]
fn a_helpers_result_is_short() {
    let mut agent = with_helpers(1);
    let Step::Ask(_) = agent.start("Compare", "") else { panic!() };
    agent.reply(r#"{"tool":"helper","args":{"task":"Read everything","tools":["lookup"]}}"#);
    let long = "x".repeat(5000);
    let step = agent.reply(&format!(r#"{{"final":"{long}"}}"#));
    let Step::Ask(req) = step else { panic!("{step:?}") };
    assert!(req.prompt.contains("(cut here)"));
    assert!(!req.prompt.contains(&"x".repeat(1600)));
}

/// A helper at work is saved and opened with the task, with the same tools.
#[test]
fn a_helper_at_work_is_saved_and_opened() {
    let mut agent = with_helpers(2);
    let Step::Ask(_) = agent.start("Compare", "") else { panic!() };
    agent.reply(r#"{"tool":"helper","args":{"task":"Price at supplier A","tools":["lookup"],"name":"A"}}"#);
    let Step::Run(call) = agent.reply(r#"{"tool":"lookup","args":{"q":"A"}}"#) else { panic!() };
    let snap = agent.snapshot();
    let mut b = Agent::open(Config { delegate_calls: 4, ..cfg() }, tools(), &snap, microagent::Reopen::new(vec![]).sealed(true).team(Team::new(2).helpers())).expect("opens");
    assert_eq!(b.at_work(), vec![(AgentId(1), "A")]);
    // Without extensions a host tool's call is run as before (it was never an extension's).
    let step = b.resume();
    assert!(matches!(step, Step::Run(ref c) if c.id == call.id), "{step:?}");
    let step = b.result(call.id, ToolOutput::ok("A: 10 baht"));
    let Step::Ask(req) = step else { panic!("{step:?}") };
    assert!(req.system.contains("\"lookup\"") && !req.system.contains("\"note\""));
}

// ---------------------------------------------------------------- 13.6: limits

/// 13.6: no more agents in one task than the host allows; a further one is refused, and the count
/// is kept in the snapshot.
#[test]
fn no_more_agents_than_the_most() {
    let mut agent = Agent::new(cfg(), tools()).with_team(Team::new(2).helpers().most(2));
    let Step::Ask(_) = agent.start("Compare", "") else { panic!() };
    agent.reply(r#"{"tools":[{"tool":"helper","args":{"task":"Price at supplier A","tools":["lookup"]}},{"tool":"helper","args":{"task":"Price at supplier B","tools":["lookup"]}}]}"#);
    for id in 1..=2 {
        agent.focus(AgentId(id)).unwrap();
        agent.reply(r#"{"final":"done"}"#);
    }
    let snap = agent.snapshot();
    let mut agent = Agent::open(cfg(), tools(), &snap, microagent::Reopen::new(vec![]).sealed(true).team(Team::new(2).helpers().most(2))).unwrap();
    let step = agent.reply(r#"{"tool":"helper","args":{"task":"Price at supplier C","tools":["lookup"]}}"#);
    let Step::Ask(req) = step else { panic!("{step:?}") };
    assert!(req.prompt.contains("Not done: this task may start at most 2 agents"), "{}", req.prompt);
    assert!(agent.at_work().is_empty());
}

/// 13.6: the task's money limit holds for every agent together. Once the helpers' requests reach
/// it, none asks the model again, and the task ends at the limit.
#[test]
fn the_cost_limit_holds_for_every_agent_together() {
    use microagent::{Price, Reply, Usage};
    let price = Price { input: 1_000_000.0, cached: 0.0, output: 0.0 };
    // Each request costs 1.00; the task may spend 4.00.
    let config = Config { price, cost_limit: 4.0, ..cfg() };
    let mut agent = Agent::new(config, tools()).with_team(Team::new(3).helpers());
    let paid = |text: &str| Reply::text(text).usage(Usage { input: 1, cached: 0, output: 0 });
    let Step::Ask(_) = agent.start("Compare", "") else { panic!() };
    agent.reply_with(paid(r#"{"tools":[{"tool":"helper","args":{"task":"Price at supplier A","tools":["lookup"]}},{"tool":"helper","args":{"task":"Price at supplier B","tools":["lookup"]}},{"tool":"helper","args":{"task":"Price at supplier C","tools":["lookup"]}}]}"#));
    // Each helper alone is far under the limit; together they reach it.
    for id in 1..=3 {
        agent.focus(AgentId(id)).unwrap();
        agent.reply_with(paid(r#"{"tool":"lookup","args":{"q":"x"}}"#));
    }
    assert_eq!(agent.spent().1, 4.0);
    let runs: Vec<ToolCall> = agent.ready().into_iter().filter_map(|r| if let Step::Run(c) = r.step { Some(c) } else { None }).collect();
    assert_eq!(runs.len(), 3, "calls under way finish");
    let mut step = Step::Question(String::new());
    for c in &runs {
        step = agent.result(c.id, ToolOutput::ok("x: 1"));
    }
    match step {
        Step::Done(o) => assert_eq!(o.stop, Stop::Limit("cost".into())),
        other => panic!("{other:?}"),
    }
    let ended: Vec<&str> = agent.trace().iter().filter(|e| e.kind == "stop").map(|e| e.text.as_str()).collect();
    assert_eq!(ended.iter().filter(|t| t.contains("stopped at the cost limit")).count(), 4, "three helpers and the lead: {ended:?}");
}
