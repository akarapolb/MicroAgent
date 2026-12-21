//! The chat: the person's own tasks, one message after another, in a world they picked. The same
//! agent and the same world go on from one message to the next (`Config::chat`, `{"do":"say"}`);
//! a permission given "for this task" ends with its message. The model here is a script: no
//! paid model is called.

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
