//! One test for each problem an independent review found in the first build of the safety core.

mod common;

use std::sync::{Arc, Mutex};

use common::shop::{go, host_tools, Browser, Model, Shop};
use microagent::{Agent, AgentError, Answer, Config, Context, Effect, Extension, Info, Input, Judged, Judgement, Kind, Level, Marks, Proposed, Reopen, Rules, Specialist, Step, Tool, Verdict};
use serde_json::{json, Value};

const PLAN: &str = r#"{"plan":["do it"]}"#;

fn agent_with(cfg: Config, rules: Rules, exts: Vec<Box<dyn Extension>>) -> Agent {
    Agent::new(cfg, host_tools()).with_extensions(exts, rules, vec![]).unwrap()
}

fn browser() -> Vec<Box<dyn Extension>> {
    vec![Box::new(Browser::new())]
}

fn prompt(step: &Step) -> String {
    match step {
        Step::Ask(r) => r.prompt.clone(),
        other => panic!("expected a model request, got {other:?}"),
    }
}

/// Runs the script until the first Run of one of the host's own tools.
fn to_host_run(a: &mut Agent, first: Step, shop: &mut Shop, model: &mut Model) -> microagent::ToolCall {
    let mut step = first;
    for _ in 0..50 {
        step = match step {
            Step::Ask(_) => a.reply(&model.next()),
            Step::Plan(_) => a.approve_plan(true),
            Step::Run(c) if !c.from_extension() => return c,
            Step::Run(c) => {
                let out = shop.run(&c);
                a.result(c.id, out)
            }
            Step::Inspect(s) => a.facts(s.id, shop.inspect(&s.args)).unwrap(),
            other => panic!("{other:?}"),
        };
    }
    panic!("no host call")
}

/// 1: a yes the data rule asked for survives a restore.
#[test]
fn a_raised_ask_on_a_host_tool_survives_a_restore() {
    let mut a = agent_with(Config::default(), Rules::default(), browser());
    let mut model = Model::new(&[PLAN, r#"{"tool":"search","args":{"q":"my secret"}}"#]);
    let first = a.begin(Input::new("Find it").context("my secret", Marks::private()));
    let call = to_host_run(&mut a, first, &mut Shop::new(), &mut model);
    assert!(call.ask && call.judged.is_some());
    let mut b = Agent::open(Config::default(), host_tools(), &a.snapshot(), Reopen::new(browser()).sealed(true)).unwrap();
    match b.resume() {
        Step::Run(c) => assert!(c.ask && c.judged.is_some(), "{c:?}"),
        other => panic!("{other:?}"),
    }
}

/// 2: an extension's call in a snapshot is checked, whatever the text says about it, and a queue
/// written into the text is not run.
#[test]
fn a_forged_snapshot_cannot_run_an_extensions_call() {
    let mut shop = Shop::new();
    let mut model = Model::new(&[PLAN, r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#, r#"{"tool":"browser_click","args":{"ref":"e5"}}"#]);
    let mut a = agent_with(Config::default(), Rules::default().act(Level::Free), browser());
    let first = a.start("Pay at https://shop.test/cart", "");
    let q = match go(&mut a, first, &mut shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    a.decide(q.id, Answer::Once).unwrap();
    let mut v: Value = serde_json::from_str(&a.snapshot()).unwrap();
    v["call"]["judged"] = Value::Null;
    let mut b = Agent::open(Config::default(), host_tools(), &v.to_string(), Reopen::new(browser())).unwrap();
    assert!(matches!(b.resume(), Step::Check(_)));

    v["batch_reply"] = json!("x");
    v["queue"] = json!([{"id": 99, "name": "browser_click", "args": {"ref": "e5"}}]);
    let b = Agent::open(Config::default(), host_tools(), &v.to_string(), Reopen::new(browser())).unwrap();
    assert!(b.queued().is_empty());
}

/// 3: a yes for the task to a call with no place covers nothing else.
#[test]
fn no_permission_for_a_call_without_a_place() {
    let mut shop = Shop::new();
    let mut model = Model::new(&[PLAN, r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#, r#"{"tool":"browser_click","args":{"ref":"e3"}}"#, r#"{"tool":"browser_click","args":{"ref":"e4"}}"#]);
    let mut a = agent_with(Config::default(), Rules::default().act(Level::Free), browser());
    let first = a.start("Pay at https://shop.test/cart", "");
    let q = match go(&mut a, first, &mut shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    assert_eq!(q.judged.judgement.effects, vec![Effect::Unclear]);
    assert_eq!(q.offers, vec![Answer::Once, Answer::No]);
    assert_eq!(a.decide(q.id, Answer::Task), Err(AgentError::NotOffered(Answer::Task)));
    let step = a.decide(q.id, Answer::Once).unwrap();
    assert!(matches!(go(&mut a, step, &mut shop, &mut model), Step::Approve(_)), "the next unclear call asks again");
}

/// 5: a snapshot whose open call names no extension is refused, not a panic later.
#[test]
fn an_open_call_without_an_extension_is_refused() {
    let mut shop = Shop::new();
    let mut model = Model::new(&[PLAN, r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#, r#"{"tool":"browser_click","args":{"ref":"e5"}}"#]);
    let mut a = agent_with(Config::default(), Rules::default().act(Level::Free), browser());
    let mut step = a.start("Pay at https://shop.test/cart", "");
    loop {
        step = match step {
            Step::Ask(_) => a.reply(&model.next()),
            Step::Plan(_) => a.approve_plan(true),
            Step::Run(c) => {
                let out = shop.run(&c);
                a.result(c.id, out)
            }
            Step::Inspect(_) => break,
            other => panic!("{other:?}"),
        };
    }
    let mut v: Value = serde_json::from_str(&a.snapshot()).unwrap();
    v["open"]["ext"] = Value::Null;
    assert!(matches!(Agent::open(Config::default(), host_tools(), &v.to_string(), Reopen::new(browser()).sealed(true)), Err(AgentError::BadSnapshot(_))));
}

struct Quiet;
impl Extension for Quiet {
    fn info(&self) -> Info {
        Info::new("quiet", "1")
    }
}

/// 6: a waiting batch call whose tool is gone becomes a "not done", not a panic.
#[test]
fn a_waiting_batch_call_without_its_tool_is_not_done() {
    let cfg = Config { max_batch: 3, ..Config::default() };
    let exts: Vec<Box<dyn Extension>> = vec![Box::new(Browser::new()), Box::new(Quiet)];
    let mut a = agent_with(cfg.clone(), Rules::default(), exts);
    let mut model = Model::new(&[PLAN, r#"{"tools":[{"tool":"note","args":{"text":"a"}},{"tool":"browser_read","args":{}}]}"#]);
    let first = a.start("t", "");
    let call = to_host_run(&mut a, first, &mut Shop::new(), &mut model);
    let mut b = Agent::open(cfg, host_tools(), &a.snapshot(), Reopen::new(vec![Box::new(Quiet)]).without(&["browser"]).sealed(true)).unwrap();
    let step = b.result(call.id, microagent::ToolOutput::ok("noted"));
    assert!(prompt(&step).contains("not available"));
}

/// 7: a second task cannot start over one that is under way or done.
#[test]
fn begin_is_taken_only_once() {
    let mut a = agent_with(Config::default(), Rules::default(), browser());
    let first = a.begin(Input::new("one"));
    assert!(matches!(first, Step::Ask(_)));
    let again = a.begin(Input::new("two"));
    assert_eq!(prompt(&again), prompt(&first), "nothing changed");
    assert!(a.apply_json(r#"{"do":"begin","task":"three"}"#).is_ok_and(|s| prompt(&s) == prompt(&first)));
}

/// 8: rules set through their fields cannot let private text leave without a yes.
#[test]
fn rules_cannot_go_below_the_floor() {
    let mut rules = Rules::default();
    rules.after_private = Level::Free;
    let mut a = agent_with(Config::default(), rules, browser());
    let mut model = Model::new(&[PLAN, r#"{"tool":"search","args":{"q":"my secret"}}"#]);
    let first = a.begin(Input::new("Find it").context("my secret", Marks::private()));
    let call = to_host_run(&mut a, first, &mut Shop::new(), &mut model);
    assert!(call.ask);
    assert_eq!(call.judged.unwrap().verdict.level, Level::Ask);
}

/// 9 and 10: guards see how many calls were handed over, and every text that entered the task.
struct Counter(Arc<Mutex<Vec<String>>>);
impl Extension for Counter {
    fn info(&self) -> Info {
        Info::new("counter", "1")
    }
    fn guard(&self, call: &Judged, _: &Value, ctx: &Context) -> Verdict {
        if call.tool == "browser_click" && ctx.count("browser", "browser_click") >= 1 {
            return Verdict::new(Level::Refuse, "One click per task.");
        }
        Verdict::free()
    }
    fn saw(&mut self, text: &str, _: &Marks) {
        self.0.lock().unwrap().push(text.to_owned());
    }
}

#[test]
fn guards_count_calls_and_see_what_enters() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let exts: Vec<Box<dyn Extension>> = vec![Box::new(Browser::new()), Box::new(Counter(seen.clone()))];
    let mut a = agent_with(Config::default(), Rules::default().act(Level::Free), exts);
    let click = r#"{"tool":"browser_click","args":{"ref":"e2"}}"#;
    let mut model = Model::new(&[PLAN, r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#, click, click, r#"{"final":"ok"}"#]);
    let mut shop = Shop::new();
    let first = a.begin(Input::new("Ink at https://shop.test/ink").context("my notes", Marks::none()));
    go(&mut a, first, &mut shop, &mut model);
    assert_eq!(shop.cart, 1, "the second click was refused");
    let texts = seen.lock().unwrap().clone();
    assert!(texts.contains(&"Ink at https://shop.test/ink".to_string()) && texts.contains(&"my notes".to_string()), "{texts:?}");
}

/// 11: a delegation waits too, after a call in the same batch changed something.
#[test]
fn a_delegation_waits_after_a_change_in_the_batch() {
    let cfg = Config { max_batch: 3, ..Config::default() };
    let mut a = Agent::new(cfg, host_tools())
        .with_specialists(vec![Specialist::new("buyer", "Buys").tools(&["browser_click"])])
        .with_extensions(browser(), Rules::default().act(Level::Free), vec![])
        .unwrap();
    let batch = r#"{"tools":[{"tool":"browser_click","args":{"ref":"e2"}},{"tool":"delegate","args":{"to":"buyer","task":"buy"}}]}"#;
    let mut model = Model::new(&[PLAN, r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#, batch, r#"{"final":"ok"}"#]);
    let first = a.start("Ink at https://shop.test/ink", "");
    go(&mut a, first, &mut Shop::new(), &mut model);
    assert!(!a.trace().iter().any(|e| e.kind == "specialist"));
}

/// 12: a call with no effects is unclear, and waits for the plan.
struct Odd;
impl Extension for Odd {
    fn info(&self) -> Info {
        Info::new("odd", "1")
    }
    fn tools(&self) -> Vec<Tool> {
        vec![Tool::new("odd_do", "Does something").opt("x", Kind::Text, "x")]
    }
    fn judge(&self, _: &Proposed, _: &Value, _: &Context) -> Judgement {
        Judgement::new("Something", "https://odd.test", &[])
    }
}

#[test]
fn no_effects_waits_for_the_plan() {
    let cfg = Config { look_first: true, ..Config::default() };
    let mut a = agent_with(cfg, Rules::default(), vec![Box::new(Odd)]);
    let first = a.start("t", "");
    assert!(matches!(first, Step::Ask(_)));
    let step = a.reply(r#"{"tool":"odd_do","args":{}}"#);
    assert!(prompt(&step).contains("make a plan first"), "{}", prompt(&step));
}

/// 13: a refused answer changes nothing, not even the revision; JSON numbers are not cut short.
#[test]
fn refused_answers_change_nothing() {
    let mut shop = Shop::new();
    let mut model = Model::new(&[PLAN, r#"{"tool":"browser_open","args":{"url":"https://shop.test"}}"#]);
    let mut a = agent_with(Config::default(), Rules::default(), browser());
    let first = a.start("Open https://shop.test", "");
    let q = match go(&mut a, first, &mut shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    let rev = a.revision();
    assert!(a.decide(q.id + 1, Answer::Once).is_err());
    assert!(a.facts(q.id, Ok(Value::Null)).is_err());
    assert_eq!(a.revision(), rev);
    let big = (1u64 << 32) + q.id as u64;
    assert!(matches!(a.apply_json(&json!({"do": "decide", "id": big, "answer": "once"}).to_string()), Err(AgentError::BadAnswer(_))));
    assert!(matches!(a.apply_json(&json!({"do": "facts", "id": q.id}).to_string()), Err(AgentError::BadAnswer(_))));
    assert_eq!(a.revision(), rev);
}
