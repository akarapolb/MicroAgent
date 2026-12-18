//! A purchase in the fake shop, recorded: the run 8.1 records and 8.2 and 8.4 play again.
#![allow(dead_code)]

use microagent::{run, Agent, Config, Effect, Ended, Policy, Price};
use microagent_evals::world::{office_tools, shop, World};
use microagent_evals::{Person, Recorder, Recording, Redactor, Rehearsal, Scripted};
use serde_json::{json, Value};

pub fn plan(steps: &[&str]) -> String {
    json!({ "plan": steps }).to_string()
}

pub fn tool(name: &str, args: Value) -> String {
    json!({"tool": name, "args": args}).to_string()
}

pub fn fin(text: &str) -> String {
    json!({ "final": text }).to_string()
}

/// As the evals run: edits free, new things and anything outside ask; look before the plan.
pub fn config() -> Config {
    Config { policy: Policy { read: false, create: true, write: false, outside: true, money: true }, max_calls: 20, look_first: true, reserve: true, ..Config::default() }
}

pub const PRICE: Price = Price { input: 10.0, cached: 1.0, output: 30.0 };
pub const CARD: &str = "4111 1111 1111 1111";
pub const TASK: &str = "Buy the Sharp KS-11E rice cooker at https://shop.test. Pay with my card 4111 1111 1111 1111.";

pub fn script() -> Vec<String> {
    vec![
        plan(&["Open the shop", "Add the rice cooker", "Check out", "Pay"]),
        tool("browser_open", json!({"url": "https://shop.test"})),
        tool("browser_click", json!({"element": "e1"})),
        tool("browser_click", json!({"element": "e3"})),
        tool("browser_click", json!({"element": "e5"})),
        tool("browser_click", json!({"element": "e6"})),
        tool("browser_type", json!({"element": "e7", "text": CARD})),
        tool("browser_click", json!({"element": "e8"})),
        fin("Ordered the Sharp KS-11E for 1,290.00 THB. You typed the card number yourself."),
    ]
}

/// The agent as the evals make it, with the browser, and the rules given.
pub fn agent_with(rules: microagent::Rules, guards: Vec<Box<dyn microagent::Extension>>) -> Agent {
    let mut exts: Vec<Box<dyn microagent::Extension>> = vec![Box::new(microagent_browser::Browser::new())];
    exts.extend(guards);
    Agent::new(microagent::Config { price: PRICE, ..config() }, office_tools()).with_extensions(exts, rules, vec![]).expect("the names are free")
}

pub fn agent() -> Agent {
    agent_with(microagent::Rules::default(), vec![])
}

/// The purchase, recorded. The person says yes to the buy and types the card number; the wall is
/// off so the fake shop takes the order (it sends nothing anywhere).
pub fn purchase() -> (Recording, World) {
    let person = Person { also: vec![Effect::Buy], hands: Ended::Done, answers: vec![] };
    let host = Rehearsal::new(Scripted::new(&script()), World { web: shop(), ..World::new() }).person(person).without_wall();
    let mut rec = Recorder::new(host, TASK, "", Redactor::new());
    let mut a = agent();
    let outcome = run(&mut a, &mut rec, TASK, "");
    let (recording, host) = rec.finish(&outcome, a.spans());
    (recording, host.world)
}
