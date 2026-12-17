//! Saving a task with extensions and opening it again: what survives, what is dropped, and why a
//! call that may have happened is never run twice.

mod common;

use common::shop::{go, host_tools, Browser, Model, Shop};
use microagent::{Agent, AgentError, Answer, Config, Context, Effect, Ended, Extension, Grant, Info, Judged, Level, Reopen, Rules, Step, Stop, Verdict};
use serde_json::{json, Value};

const PLAN: &str = r#"{"plan":["open the cart","pay"]}"#;
const CART: &str = r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#;
const BUY: &str = r#"{"tool":"browser_click","args":{"ref":"e5"}}"#;
const TASK: &str = "Pay for my cart at https://shop.test/cart";

fn agent() -> Agent {
    Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap()
}

fn reopen() -> Reopen {
    Reopen::new(vec![Box::new(Browser::new())]).sealed(true)
}

fn open(snap: &str, with: Reopen) -> Agent {
    Agent::open(Config::default(), host_tools(), snap, with).expect("opens")
}

fn prompt(step: &Step) -> String {
    match step {
        Step::Ask(r) => r.prompt.clone(),
        other => panic!("expected a model request, got {other:?}"),
    }
}

/// Runs to the question about the order, saying yes for the shop for the whole task.
fn to_the_order(shop: &mut Shop) -> (Agent, Step) {
    let mut model = Model::new(&[PLAN, CART, BUY]);
    let mut a = agent();
    let first = a.start(TASK, "");
    let q = match go(&mut a, first, shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    assert_eq!(q.judged.judgement.effects, vec![Effect::Act]);
    let step = a.decide(q.id, Answer::Task).unwrap();
    let step = go(&mut a, step, shop, &mut model);
    assert!(matches!(&step, Step::Approve(o) if o.judged.judgement.effects == vec![Effect::Buy]));
    (a, step)
}

/// Sequence 4: saved while the order waits for a yes, opened a day later when the page is gone.
/// The model repeats the steps, and the order is placed once, with no second ask.
#[test]
fn a_yes_after_reopening_holds_for_exactly_the_same_order() {
    let mut shop = Shop::new();
    let (a, step) = to_the_order(&mut shop);
    let snap = a.snapshot();
    let saved_id = match step {
        Step::Approve(q) => q.id,
        _ => unreachable!(),
    };
    drop(a);

    let mut shop = Shop::new(); // a new browser: the page is gone
    let mut b = open(&snap, reopen());
    let q = match b.resume() {
        Step::Approve(q) => q,
        other => panic!("the same question comes back: {other:?}"),
    };
    assert_eq!(q.id, saved_id);
    let step = b.decide(q.id, Answer::Once).unwrap();
    // It looks again before acting; the page is gone, so the yes is kept and the model repeats.
    let step = match step {
        Step::Inspect(s) => b.facts(s.id, shop.inspect(&s.args)).unwrap(),
        other => panic!("{other:?}"),
    };
    assert!(prompt(&step).contains("Repeat the steps"), "{}", prompt(&step));
    let mut model = Model::new(&[CART, BUY, r#"{"final":"Ordered."}"#]);
    let o = match go(&mut b, step, &mut shop, &mut model) {
        Step::Done(o) => o,
        other => panic!("no second ask: {other:?}"),
    };
    assert_eq!(o.stop, Stop::Done);
    assert!(shop.ordered);
    assert!(!b.trace().iter().any(|e| e.kind == "approve"), "the cart ran under the saved permission, the order under the kept yes");
}

/// Sequence 5: as 4, but the total is different now. Asked again.
#[test]
fn a_kept_yes_does_not_cover_a_different_total() {
    let mut shop = Shop::new();
    let (a, _) = to_the_order(&mut shop);
    let snap = a.snapshot();
    let mut shop = Shop::new();
    shop.total = "120.00 THB".into();
    let mut b = open(&snap, reopen());
    let q = match b.resume() {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    let step = b.decide(q.id, Answer::Once).unwrap();
    let mut model = Model::new(&[CART, BUY]);
    let step = go(&mut b, step, &mut shop, &mut model);
    let q2 = match step {
        Step::Approve(q2) => q2,
        other => panic!("asked again: {other:?}"),
    };
    assert!(q2.judged.judgement.facts.iter().any(|f| f.value == "120.00 THB"));
    assert!(!shop.ordered);
    // The kept yes for 100 is gone, since the same button was asked about again.
    let v: Value = serde_json::from_str(&b.snapshot()).unwrap();
    assert_eq!(v["permissions"]["kept"], json!([]));
}

/// Sequence 9: saved after the order was handed to the host. Opened again, it is checked, never run.
#[test]
fn a_call_that_may_have_happened_is_checked_not_run_again() {
    let mut shop = Shop::new();
    let (mut a, step) = to_the_order(&mut shop);
    let q = match step {
        Step::Approve(q) => q,
        _ => unreachable!(),
    };
    let run = match a.decide(q.id, Answer::Once).unwrap() {
        Step::Run(c) => c,
        other => panic!("{other:?}"),
    };
    let snap = a.snapshot(); // the host saves before carrying it out, then the power goes
    let mut b = open(&snap, reopen());
    let check = match b.resume() {
        Step::Check(c) => c,
        other => panic!("never a second Run: {other:?}"),
    };
    assert_eq!(check.id, run.id);
    assert_eq!(check.judged.as_ref().map(|j| j.judgement.effects.clone()), Some(vec![Effect::Buy]));
    let step = b.settle(check.id, Ended::Unknown).unwrap();
    assert!(prompt(&step).contains("It is not known whether this happened"));
    // A host that knows the result can give it instead.
    let mut c = open(&snap, reopen());
    let step = c.result(run.id, microagent::ToolOutput::ok("Order 77 was placed."));
    assert!(prompt(&step).contains("Order 77"));
    // And one that knows no Check says "unknown".
    let mut d = open(&snap, reopen());
    let step = d.unsupported();
    assert!(prompt(&step).contains("not known"));
}

/// Sequence 10: an older snapshot than the host has seen.
#[test]
fn an_old_snapshot_is_refused() {
    let mut shop = Shop::new();
    let (a, _) = to_the_order(&mut shop);
    let old = a.snapshot();
    let rev = a.revision();
    assert!(rev > 3, "the revision goes up with every step");
    assert_eq!(Agent::open(Config::default(), host_tools(), &old, reopen().latest(rev + 1)).err(), Some(AgentError::OldSnapshot));
    assert!(Agent::open(Config::default(), host_tools(), &old, reopen().latest(rev)).is_ok());
}

struct Guard(Value);

impl Extension for Guard {
    fn info(&self) -> Info {
        Info::new("guard", "1.0.0")
    }
    fn guard(&self, _: &Judged, _: &Value, _: &Context) -> Verdict {
        Verdict::free()
    }
    fn save(&self) -> Value {
        self.0.clone()
    }
}

/// Sequence 19: opened without its guard.
#[test]
fn a_missing_guard_stops_the_task_from_opening() {
    let exts: Vec<Box<dyn Extension>> = vec![Box::new(Browser::new()), Box::new(Guard(json!({"seen": 3})))];
    let mut a = Agent::new(Config::default(), host_tools()).with_extensions(exts, Rules::default(), vec![]).unwrap();
    a.start(TASK, "");
    let snap = a.snapshot();
    assert_eq!(Agent::open(Config::default(), host_tools(), &snap, reopen()).err(), Some(AgentError::MissingExtension("guard".into())));
    // Left out on purpose: it opens, the trace says so, and the guard's state is kept.
    let b = open(&snap, reopen().without(&["guard"]));
    assert!(b.trace().iter().any(|e| e.text.contains("without the extension guard")));
    let again: Value = serde_json::from_str(&b.snapshot()).unwrap();
    assert_eq!(again["extensions"]["guard"]["state"], json!({"seen": 3}));
    assert_eq!(again["extensions"]["browser"]["state"]["site"], "", "the browser saved its own state");
}

#[test]
fn an_extension_that_cannot_load_its_state_stops_the_task_from_opening() {
    let mut a = agent();
    a.start(TASK, "");
    let snap = a.snapshot().replace(r#""version":"0.1.0""#, r#""version":"9.0.0""#);
    assert!(matches!(Agent::open(Config::default(), host_tools(), &snap, reopen()), Err(AgentError::Extension { name, .. }) if name == "browser"));
}

/// Without the host's seal nothing in the text can give more than it takes.
#[test]
fn an_unsealed_snapshot_loses_its_permissions_and_its_plan() {
    let mut shop = Shop::new();
    let (a, _) = to_the_order(&mut shop);
    let snap = a.snapshot();
    let sealed = open(&snap, reopen());
    assert_eq!(sealed.grants().len(), 1, "the permission for the shop came back");
    let mut b = open(&snap, Reopen::new(vec![Box::new(Browser::new())]).always(vec![Grant::new("browser", "https://other.test", &[Effect::Act], true)]));
    assert_eq!(b.grants().len(), 1);
    assert!(b.grants()[0].always, "only what the host passed in");
    let v: Value = serde_json::from_str(&b.snapshot()).unwrap();
    assert_eq!(v["data"]["marks"], json!({"outside": true, "private": true}));
    assert_eq!(v["data"]["addresses"], json!([]));
    // The plan's approval went, so the order is not even asked about: the model plans again.
    let step = match b.resume() {
        Step::Inspect(s) => b.facts(s.id, shop.inspect(&s.args)).unwrap(),
        other => panic!("the open call is judged again: {other:?}"),
    };
    assert!(prompt(&step).contains("make a plan first"), "{}", prompt(&step));
}

/// A snapshot written by 0.5 still opens, and its text counts as outside and private.
#[test]
fn a_version_1_snapshot_still_opens() {
    let v1 = include_str!("snapshots/v1.json");
    let mut plain = Agent::restore(Config::default(), host_tools(), v1).expect("restore reads version 1");
    assert!(matches!(plain.resume(), Step::Ask(_)));
    let b = open(v1, reopen());
    let v: Value = serde_json::from_str(&b.snapshot()).unwrap();
    assert_eq!(v["v"], 2);
    assert_eq!(v["data"]["marks"], json!({"outside": true, "private": true}));
}

#[test]
fn a_damaged_or_newer_snapshot_is_refused() {
    let mut a = agent();
    a.start(TASK, "");
    let snap = a.snapshot();
    let needs_more = snap.replace(r#""needs":["extensions"]"#, r#""needs":["extensions","teleport"]"#);
    assert!(matches!(Agent::open(Config::default(), host_tools(), &needs_more, reopen()), Err(AgentError::BadSnapshot(w)) if w.contains("teleport")));
    assert!(Agent::open(Config::default(), host_tools(), r#"{"v":2}"#, reopen()).is_err());
    assert!(Agent::restore(Config::default(), host_tools(), &snap).is_err(), "the old way refuses a task with extensions");
}

#[test]
fn the_call_limit_can_be_raised_without_saving() {
    let mut model = Model::new(&[PLAN, CART, CART, r#"{"final":"ok"}"#]);
    let mut shop = Shop::new();
    let mut a = Agent::new(Config { max_calls: 1, ..Config::default() }, host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default().act(Level::Free), vec![]).unwrap();
    let first = a.start(TASK, "");
    a.set_max_calls(5);
    match go(&mut a, first, &mut shop, &mut model) {
        Step::Done(o) => assert_eq!((o.stop, o.calls), (Stop::Done, 2)),
        other => panic!("{other:?}"),
    }
}
