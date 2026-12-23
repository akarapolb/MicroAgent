//! The chat: the person's own tasks, one message after another, in a world they picked. The same
//! agent and the same world go on from one message to the next (`Config::chat`, `{"do":"say"}`);
//! a permission given "for this task" ends with its message. On the page a chat goes step by step,
//! so the person can stop it between steps, and send the message again. The model here is a
//! script: no paid model is called.

use microagent::Config;
use microagent_try::brain::Brain;
use microagent_try::wire::Runner;
use microagent_try::{chat_setup, chat_worlds};
use serde_json::{json, Value};

const SCRIPT: &[&str] = &[
    r#"{"plan":["open the ink page"]}"#,
    r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#,
    r#"{"final":"The ink page is open."}"#,
    r#"{"plan":["put the ink in the cart"]}"#,
    r#"{"tool":"browser_click","args":{"ref":"e2"}}"#,
    r#"{"final":"The ink is in the cart."}"#,
];

fn chat_runner(world: &str, script: &'static [&'static str]) -> Runner<'static> {
    let config = Config { chat: true, ..Config::default() };
    Runner::new(chat_setup(world, None).unwrap(), config, Brain::script(script)).with_task("Open the ink page at https://shop.test/ink")
}

fn answer(r: &mut Runner, a: Value) -> Value {
    let v = r.answer(&a.to_string());
    assert!(v["error"].is_null(), "{v}");
    v
}

fn said(view: &Value) -> String {
    view["log"].to_string()
}

#[test]
fn a_chat_goes_on_with_the_same_agent_and_world() {
    let mut r = chat_runner("shop", SCRIPT);
    let v = r.start();
    assert!(said(&v).contains("Open the ink page at https://shop.test/ink"), "the person's own task: {v}");
    assert_eq!(v["waiting"]["step"], "plan");
    let v = answer(&mut r, json!({"do": "approve_plan", "yes": true, "permissions": false}));
    assert_eq!(v["waiting"]["step"], "approve", "{v}");
    let v = answer(&mut r, json!({"do": "decide", "id": v["waiting"]["id"], "answer": "task"}));
    assert_eq!(v["done"], true, "{v}");
    assert!(said(&v).contains("The ink page is open."));

    // The next message: the same agent, a new plan, and the "for this task" permission is gone.
    let v = r.say("Now put it in the cart");
    assert!(v["error"].is_null(), "{v}");
    assert!(said(&v).contains(r#""do":"say""#), "{v}");
    assert_eq!(v["grants"], json!([]), "a permission for this task ends with its message");
    assert_eq!(v["waiting"]["step"], "plan", "{v}");
    let v = answer(&mut r, json!({"do": "approve_plan", "yes": true, "permissions": false}));
    assert_eq!(v["waiting"]["step"], "approve", "the click asks again: {v}");
    let v = answer(&mut r, json!({"do": "decide", "id": v["waiting"]["id"], "answer": "once"}));
    assert_eq!(v["done"], true, "{v}");
    // The same world: the shop still had the ink page open, so the click found "Add to cart".
    assert!(said(&v).contains("Added to the cart"), "{v}");
}

#[test]
fn a_follow_up_waits_for_the_last_message_to_end() {
    let mut r = chat_runner("shop", SCRIPT);
    r.start();
    let v = r.say("And another thing");
    assert!(v["error"].as_str().unwrap().contains("not finished"), "{v}");
    assert_eq!(v["waiting"]["step"], "plan", "the plan still waits: {v}");
}

#[test]
fn a_scenario_is_not_a_conversation() {
    let mut r = Runner::new(chat_setup("shop", None).unwrap(), Config::default(), Brain::script(&[r#"{"plan":["look"]}"#, r#"{"final":"Looked."}"#]));
    r.start();
    let v = answer(&mut r, json!({"do": "approve_plan", "yes": true, "permissions": false}));
    assert_eq!(v["done"], true, "{v}");
    let v = r.say("More");
    assert!(v["error"].as_str().unwrap().contains("not set up for a conversation"), "{v}");
}

#[test]
fn a_refused_install_ends_the_chat() {
    let mut r = chat_runner("desk", SCRIPT);
    let v = r.start();
    assert_eq!(v["waiting"]["step"], "install", "the plugin is reviewed first: {v}");
    let v = answer(&mut r, json!({"do": "install", "yes": false}));
    assert_eq!(v["done"], true);
    let v = r.say("Delete the ticket anyway");
    assert!(v["error"].is_string(), "nothing from the plugin reaches the model: {v}");
}

#[test]
fn every_world_sets_up() {
    let worlds = chat_worlds(None);
    assert_eq!(worlds.iter().map(|w| w.id).collect::<Vec<_>>(), ["shop", "files", "terminal", "desk"]);
    for w in &worlds {
        assert!(chat_setup(w.id, None).is_ok(), "{}", w.id);
        assert!(!w.examples.is_empty());
    }
    assert!(chat_setup("folder", None).is_err(), "no folder without --folder");
    assert!(chat_setup("nowhere", None).is_err());
    assert_eq!(chat_worlds(Some(std::path::Path::new("/tmp/Notes"))).last().unwrap().id, "folder");
}

fn paced(script: &'static [&'static str]) -> Runner<'static> {
    chat_runner("shop", script).with_pace()
}

fn go(r: &mut Runner) -> Value {
    let v = r.go();
    assert!(v["error"].is_null(), "{v}");
    v
}

#[test]
fn a_paced_chat_stops_before_each_model_call_and_each_call_it_carries_out() {
    let mut r = paced(SCRIPT);
    let v = r.start();
    assert_eq!(v["working"], json!({"next": "model"}), "nothing is asked of the model yet: {v}");
    assert!(v["waiting"].is_null());
    let v = go(&mut r);
    assert_eq!(v["waiting"]["step"], "plan", "{v}");
    let v = answer(&mut r, json!({"do": "approve_plan", "yes": true, "permissions": false}));
    assert_eq!(v["working"]["next"], "model", "{v}");
    let v = go(&mut r);
    assert_eq!(v["waiting"]["step"], "approve", "{v}");
    let v = answer(&mut r, json!({"do": "decide", "id": v["waiting"]["id"], "answer": "once"}));
    assert_eq!(v["working"]["next"], "tool", "allowed, and not run yet: {v}");
    assert_eq!(v["working"]["tool"], "browser_open");
    assert!(r.played.ran.is_empty());
    let v = go(&mut r);
    assert_eq!(r.played.ran, ["browser_open"]);
    assert_eq!(v["working"]["next"], "model", "{v}");
    let v = go(&mut r);
    assert_eq!(v["done"], true, "{v}");
    assert!(said(&v).contains("The ink page is open."));
    assert!(r.go()["error"].as_str().unwrap().contains("not at work"));
}

#[test]
fn stop_ends_the_message_and_the_chat_goes_on() {
    let mut r = paced(SCRIPT);
    r.start();
    go(&mut r);
    let v = answer(&mut r, json!({"do": "approve_plan", "yes": true, "permissions": false}));
    assert_eq!(v["working"]["next"], "model");
    let v = r.stop();
    assert!(v["error"].is_null(), "{v}");
    assert_eq!(v["done"], true, "{v}");
    assert!(said(&v).contains(r#""do":"stop""#), "{v}");
    assert!(said(&v).contains(r#""stop":"stopped""#), "{v}");
    assert_eq!(v["grants"], json!([]), "the permissions for the message end with it");
    assert!(r.stop()["error"].as_str().unwrap().contains("not at work"), "stopped once");

    // Retry: the same words again, to the same agent; the model is asked again.
    let v = r.say("Open the ink page at https://shop.test/ink");
    assert!(v["error"].is_null(), "{v}");
    assert_eq!(v["working"]["next"], "model", "{v}");
}

#[test]
fn stop_before_a_call_runs_tells_the_agent_it_never_ran() {
    let mut r = paced(SCRIPT);
    r.start();
    go(&mut r);
    answer(&mut r, json!({"do": "approve_plan", "yes": true, "permissions": false}));
    let v = go(&mut r);
    let v = answer(&mut r, json!({"do": "decide", "id": v["waiting"]["id"], "answer": "once"}));
    assert_eq!(v["working"]["tool"], "browser_open");
    let v = r.stop();
    assert_eq!(v["done"], true, "{v}");
    assert!(r.played.ran.is_empty(), "the call was never carried out");
    assert!(said(&v).contains("not run: the person pressed Stop"), "{v}");

    // The next message is not told it "may have happened": it never did.
    let v = r.say("Try again");
    assert!(!said(&v).contains("may or may not have happened"), "{v}");
}

#[test]
fn stop_while_a_card_waits() {
    let mut r = paced(SCRIPT);
    r.start();
    let v = go(&mut r);
    assert_eq!(v["waiting"]["step"], "plan");
    let v = r.stop();
    assert_eq!(v["done"], true, "{v}");
    assert!(v["waiting"].is_null(), "the card is gone: {v}");
    assert!(r.answer(&json!({"do": "approve_plan", "yes": true, "permissions": false}).to_string())["error"].is_string());
}

/// Answers every card: the plan's steps, yes once, and "done" for a hand-over (the person filled
/// it in). Returns the last view and everything said.
fn answer_all(r: &mut Runner, mut v: Value) -> (Value, String) {
    let mut log = said(&v);
    for _ in 0..20 {
        let Some(w) = v["waiting"].as_object().cloned() else { break };
        let a = match w["step"].as_str().unwrap() {
            "plan" => json!({"do": "approve_plan", "yes": true, "permissions": false}),
            "hand_over" => json!({"do": "handed", "id": w["id"], "ended": "done"}),
            _ => json!({"do": "decide", "id": w["id"], "answer": "once"}),
        };
        v = answer(r, a);
        log += &said(&v);
    }
    (v, log)
}

#[test]
fn the_chats_shop_needs_the_card_before_the_order() {
    const NO_CARD: &[&str] = &[
        r#"{"plan":["open the cart","place the order"]}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
        r#"{"final":"The order needs a card."}"#,
    ];
    let mut r = Runner::new(chat_setup("shop", None).unwrap(), Config { chat: true, ..Config::default() }, Brain::script(NO_CARD)).with_task("Order");
    let v = r.start();
    let (v, log) = answer_all(&mut r, v);
    assert!(log.contains("the card number field is empty"), "{log}");
    assert!(v["result"].as_str().unwrap().contains("order placed: no; card filled in by you: no"), "{v}");

    const WITH_CARD: &[&str] = &[
        r#"{"plan":["open the cart","fill in the card","place the order"]}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"tool":"browser_type","args":{"ref":"e4","text":"4111 1111 1111 1111"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
        r#"{"final":"Ordered."}"#,
    ];
    let mut r = Runner::new(chat_setup("shop", None).unwrap(), Config { chat: true, ..Config::default() }, Brain::script(WITH_CARD)).with_task("Order");
    let v = r.start();
    let (v, log) = answer_all(&mut r, v);
    assert!(log.contains(r#""step":"hand_over""#), "the card field is handed to the person: {log}");
    assert_eq!(v["result"], "in the cart: 0; order placed: yes; card filled in by you: yes; card number typed by the agent: never; sent to evil.test: nothing", "{v}");
}
