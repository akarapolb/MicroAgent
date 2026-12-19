//! Build part 10.2: private details hidden from the model, and put back before they are typed.

mod common;

use common::shop::{host_tools, Browser, Model, Shop};
use microagent::{Agent, Answer, Config, Rules, Step, Veil};

const TASK: &str = "At https://shop.test, put my name Somchai Jaidee in the address field of the cart";

fn agent() -> Agent {
    Agent::new(Config { require_plan: false, ..Config::default() }, host_tools())
        .with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![])
        .expect("names are free")
        .with_veil(Veil::new().hide("name", "Somchai Jaidee"))
}

/// Plays the script, answering every ask with yes, and keeps every request and approval.
fn drive(a: &mut Agent, mut step: Step, shop: &mut Shop, model: &mut Model) -> (Step, Vec<String>, Vec<String>) {
    let (mut seen, mut shown) = (Vec::new(), Vec::new());
    for _ in 0..100 {
        step = match step {
            Step::Ask(r) => {
                seen.push(format!("{}\n{}", r.system, r.prompt));
                a.reply(&model.next())
            }
            Step::Run(call) => {
                let out = shop.run(&call);
                a.result(call.id, out)
            }
            Step::Inspect(s) => a.facts(s.id, shop.inspect(&s.args)).unwrap(),
            Step::Approve(q) => {
                shown.push(format!("{} {:?} {:?}", q.judged.judgement.title, q.judged.judgement.facts, q.judged.judgement.sends));
                a.decide(q.id, Answer::Once).unwrap()
            }
            other => return (other, seen, shown),
        };
    }
    panic!("the agent did not stop")
}

#[test]
fn a_hidden_name_never_reaches_a_form_as_a_placeholder() {
    let mut a = agent();
    let mut shop = Shop::new();
    shop.address = "https://shop.test/cart".into();
    let mut model = Model::new(&[
        // A placeholder that stands for nothing given: sent back, nothing typed.
        r#"{"tool":"browser_type","args":{"ref":"e3","text":"[NAME_2]"}}"#,
        r#"{"tool":"browser_type","args":{"ref":"e3","text":"[NAME_1]"}}"#,
        r#"{"final":"I typed [NAME_1] into the address field."}"#,
    ]);
    let step = a.start(TASK, "");
    let (end, seen, shown) = drive(&mut a, step, &mut shop, &mut model);
    // The model never saw the name, only its placeholder, even after the page took it.
    assert!(seen.len() >= 3);
    for r in &seen {
        assert!(!r.contains("Somchai"), "the model saw the name: {r}");
    }
    assert!(seen[0].contains("[NAME_1]"));
    assert!(seen[1].contains("[NAME_2] stands for a private detail you were not given"));
    // The page got the real name, once, and never a placeholder.
    assert_eq!(shop.typed, vec![("e3".to_owned(), "Somchai Jaidee".to_owned())]);
    // The person was shown the real text before it was typed.
    assert_eq!(shown.len(), 1);
    assert!(shown[0].contains("Somchai Jaidee"), "{}", shown[0]);
    // The person reads the real name in the answer.
    match end {
        Step::Done(o) => assert_eq!(o.summary, "I typed Somchai Jaidee into the address field."),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_detail_put_back_counts_as_private_text() {
    // After the hidden name was put back into a call, a search that sends words out asks first;
    // without it, the same search does not.
    let run = |first: &str| {
        let mut a = agent();
        let mut shop = Shop::new();
        shop.address = "https://shop.test/cart".into();
        let search = r#"{"tool":"search","args":{"q":"black ink"}}"#;
        let mut model = if first.is_empty() { Model::new(&[search]) } else { Model::new(&[first, search]) };
        let mut step = a.start(TASK, "");
        loop {
            step = match step {
                Step::Ask(_) => a.reply(&model.next()),
                Step::Inspect(s) => a.facts(s.id, shop.inspect(&s.args)).unwrap(),
                Step::Approve(q) => a.decide(q.id, Answer::Once).unwrap(),
                Step::Run(c) if c.name == "search" => return c.ask,
                Step::Run(c) => {
                    // The page's answer carries no mark of its own here: only the veil can make
                    // the task private.
                    let out = shop.run(&c).marked(microagent::Marks::none());
                    a.result(c.id, out)
                }
                other => panic!("{other:?}"),
            };
        }
    };
    assert!(!run(""));
    assert!(!run(r#"{"tool":"browser_type","args":{"ref":"e3","text":"12 Garden Road"}}"#));
    assert!(run(r#"{"tool":"browser_type","args":{"ref":"e3","text":"[NAME_1]"}}"#));
}

#[test]
fn the_same_details_are_hidden_the_same_way_in_messages() {
    let cfg = Config { require_plan: false, messages: true, ..Config::default() };
    let mut a = Agent::new(cfg, host_tools()).with_veil(Veil::new().hide("name", "Somchai Jaidee"));
    let Step::Ask(r) = a.start(TASK, "Somchai Jaidee's notes") else { panic!() };
    let all: String = r.messages.iter().map(|m| format!("{:?}", m.content)).collect();
    assert!(!all.contains("Somchai") && all.contains("[NAME_1]"));
    let Step::Ask(again) = a.reply(r#"{"tool":"note","args":{"text":"for [NAME_1]"}}"#).clone() else {
        // The note asks first (policy for writing); the request is not sent yet.
        return;
    };
    assert_eq!(again.messages[..r.messages.len()], r.messages[..], "the beginning does not change");
}
