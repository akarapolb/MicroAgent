//! Step 5.1: every tool, run through the gate on a fake browser.

mod fake;

use fake::{agent, call, el, go, page, Does, FakeBrowser, Model, PLAN};
use microagent::{Answer, Effect, Level, Step};
use microagent_browser::{Browser, TOOLS};
use serde_json::json;

fn shop() -> FakeBrowser {
    FakeBrowser::new()
        .with(
            "https://shop.test/",
            page(
                "Welcome to the shop.",
                vec![
                    el("e1", json!({"role": "link", "label": "Ink", "href": "https://shop.test/ink"}), Does::Go("https://shop.test/ink".into())),
                    el("e2", json!({"role": "textbox", "label": "Name"}), Does::Nothing),
                    el("e3", json!({"role": "textbox", "label": "City"}), Does::Nothing),
                    el("e4", json!({"role": "button", "label": "Show tip"}), Does::Dialog(json!({"kind": "alert", "text": "Ink ships free."}))),
                ],
            ),
        )
        .with("https://shop.test/ink", page("Black ink, 100.00 THB.", vec![]))
}

#[test]
fn a_fake_browser_runs_every_tool() {
    let script = [
        PLAN.to_owned(),
        call("browser_open", json!({"url": "https://shop.test"})),
        call("browser_read", json!({})),
        call("browser_scroll", json!({"direction": "down"})),
        call("browser_wait", json!({"seconds": 1})),
        call("browser_key", json!({"key": "Tab"})),
        call("browser_type", json!({"element": "e2", "text": "Dana"})),
        call("browser_fill", json!({"fields": [{"element": "e2", "text": "Dana"}, {"element": "e3", "text": "Bangkok"}]})),
        call("browser_click", json!({"element": "e4"})),
        call("browser_dialog", json!({"answer": "accept"})),
        call("browser_click", json!({"element": "e1"})),
        call("browser_back", json!({})),
        call("browser_screenshot", json!({})),
        call("browser_close", json!({})),
        r#"{"final":"done"}"#.to_owned(),
    ];
    let mut model = Model::new(&script);
    let mut b = shop();
    let mut a = agent();
    a.set_max_calls(20);
    let mut step = a.start("Look around https://shop.test", "");
    let mut asked = Vec::new();
    let outcome = loop {
        step = match go(&mut a, step, &mut b, &mut model) {
            Step::Approve(q) => {
                asked.push((q.judged.tool.clone(), q.judged.judgement.effects.clone()));
                a.decide(q.id, Answer::Task).unwrap()
            }
            Step::Done(o) => break o,
            other => panic!("{other:?}"),
        };
    };
    assert_eq!(outcome.summary, "done");
    let mut ran = b.ran.clone();
    ran.sort();
    let mut all = TOOLS.to_vec();
    all.sort();
    ran.dedup();
    assert_eq!(ran, all, "every tool ran");
    assert_eq!(b.inspected.len(), TOOLS.len() + 1, "each call was judged on the page as it was");
    assert_eq!(b.answers, vec!["accept"]);
    assert_eq!(b.typed.len(), 3);
    assert!(b.url.is_empty(), "closed");
    // Looking never asks; opening the site the person named asks once, for the task.
    assert_eq!(asked.first(), Some(&("browser_open".to_string(), vec![Effect::Act])));
    assert!(asked.iter().all(|(t, _)| !microagent_browser::LOOKS.contains(&t.as_str())), "{asked:?}");
}

#[test]
fn a_host_can_leave_a_tool_out() {
    use microagent::Extension;
    let b = Browser::new().without(&["browser_dialog"]);
    let names: Vec<String> = b.tools().into_iter().map(|t| t.name).collect();
    assert_eq!(names.len(), TOOLS.len() - 1);
    assert!(!names.contains(&"browser_dialog".to_string()));
}

#[test]
fn the_names_are_taken_once_and_the_state_is_saved() {
    use microagent::{Agent, Config, Rules};
    // The same extension twice is refused by name.
    let twice = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(Browser::new()), Box::new(Browser::new())], Rules::default(), vec![]);
    assert!(twice.is_err());

    let mut model = Model::new(&[PLAN.to_owned(), call("browser_open", json!({"url": "https://shop.test"}))]);
    let mut b = shop();
    let mut a = agent();
    let first = a.start("Look at https://shop.test", "");
    let q = match go(&mut a, first, &mut b, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    assert_eq!(q.judged.verdict.level, Level::Ask);
    let step = a.decide(q.id, Answer::Once).unwrap();
    let step = go(&mut a, step, &mut b, &mut model);
    assert!(matches!(step, Step::Done(_)), "{step:?}");
    let saved = a.snapshot();
    assert!(saved.contains(r#""site":"https://shop.test""#), "the browser keeps the site it is on: {saved}");
}
