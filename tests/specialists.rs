//! With extensions, the agent runs its specialists itself: the host sees their steps, numbered,
//! and they pass the same gate with the same permissions and marks.

mod common;

use common::shop::{go, host_tools, Browser, Model, Shop};
use microagent::{Agent, AgentId, Answer, Config, Effect, Reopen, Rules, Specialist, Step, Stop};

const DELEGATE: &str = r#"{"tool":"delegate","args":{"to":"buyer","task":"Pay for the cart at https://shop.test/cart"}}"#;

fn agent() -> Agent {
    Agent::new(Config::default(), host_tools())
        .with_specialists(vec![Specialist::new("buyer", "Buys things in a shop").tools(&["browser_open", "browser_read", "browser_click"])])
        .with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![])
        .unwrap()
}

/// Sequence 8: a specialist clicks "Place order". The question names it, and what it read marks
/// the whole task.
#[test]
fn a_specialists_order_is_asked_about_and_names_the_specialist() {
    let mut model = Model::new(&[
        r#"{"plan":["let the buyer pay"]}"#,
        DELEGATE,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"tool":"browser_read","args":{}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
        r#"{"final":"Paid 100.00 THB."}"#,
        r#"{"final":"The buyer paid."}"#,
    ]);
    let mut shop = Shop::new();
    let mut a = agent();
    let first = a.start("Pay for my ink", "");
    let q = match go(&mut a, first, &mut shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    assert_eq!(q.agent, AgentId(1));
    assert_eq!(a.specialist(), Some((AgentId(1), "buyer")));
    // The address is in the lead model's words, not the person's: it counts as sending.
    assert_eq!(q.judged.judgement.effects, vec![Effect::Send], "the specialist asks to open the shop");
    assert_eq!(q.offers, vec![Answer::Once, Answer::No]);
    let step = a.decide(q.id, Answer::Once).unwrap();
    let order = match go(&mut a, step, &mut shop, &mut model) {
        Step::Approve(o) => o,
        other => panic!("{other:?}"),
    };
    assert_eq!(order.agent, AgentId(1));
    assert_eq!(order.offers, vec![Answer::Once, Answer::No]);
    assert!(order.id > q.id, "one counter for every agent, so an old yes fits nothing");
    assert!(a.decide(q.id, Answer::Once).is_err());
    let step = a.decide(order.id, Answer::Once).unwrap();
    let o = match go(&mut a, step, &mut shop, &mut model) {
        Step::Done(o) => o,
        other => panic!("{other:?}"),
    };
    assert_eq!(o.stop, Stop::Done);
    assert!(shop.ordered);
    assert_eq!(a.specialist(), None);
    assert!(a.trace().iter().any(|e| e.text.starts_with("[buyer]")), "its trace is the task's");
    // The page the specialist read marks the whole task: the lead's search would now ask.
    let snap: serde_json::Value = serde_json::from_str(&a.snapshot()).unwrap();
    assert_eq!(snap["data"]["marks"]["outside"], true);
    assert_eq!(a.grants().len(), 0, "permissions for the task ended with it");
}

#[test]
fn a_specialist_at_work_is_saved_and_opened_with_the_task() {
    let mut model = Model::new(&[r#"{"plan":["let the buyer pay"]}"#, DELEGATE, r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#]);
    let mut shop = Shop::new();
    let mut a = agent();
    let first = a.start("Pay for my ink", "");
    let q = match go(&mut a, first, &mut shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    let snap = a.snapshot();
    let with = Reopen::new(vec![Box::new(Browser::new())]).specialists(vec![Specialist::new("buyer", "Buys things in a shop").tools(&["browser_open", "browser_read", "browser_click"])]).sealed(true);
    let mut b = Agent::open(Config::default(), host_tools(), &snap, with).expect("opens");
    match b.resume() {
        Step::Approve(q2) => {
            assert_eq!((q2.id, q2.agent), (q.id, AgentId(1)));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(b.specialist(), Some((AgentId(1), "buyer")));
    // Stopping the lead stops the specialist, and gives back what it held.
    match b.stop() {
        Step::Done(o) => assert_eq!(o.stop, Stop::Stopped),
        other => panic!("{other:?}"),
    }
    assert_eq!(b.specialist(), None);
}

#[test]
fn start_child_is_for_hosts_without_extensions() {
    let a = agent();
    let mut call = microagent::ToolCall::new("delegate", serde_json::json!({"to": "buyer", "task": "x"}));
    call.id = 1;
    assert!(a.start_child(&call).is_err());
}
