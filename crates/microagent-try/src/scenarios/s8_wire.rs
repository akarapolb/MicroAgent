//! 8. The purchase over JSON.
//!
//! A host in another language (Python, Swift, JavaScript...) drives the agent with JSON text
//! only: `step_json` turns each step into a message, and `apply_json` takes the host's answer.
//! This is scenario 1 again, printed as the messages that go each way (`out` from the agent,
//! `in` from the host). The long model texts are shortened on screen.
//!
//! The permissions the person gave are listed with `grants_json` and taken back with
//! `revoke_json`, in the same JSON as a plan's `permissions`. Taking one back changes no step.

use microagent::{Agent, Answer, Rules, ToolCall, ToolOutput};
use microagent_testkit::{host_tools, Browser};
use serde_json::{json, Value};

use crate::drive::{ask_person, line, Asked, Played, World};
use crate::fakes::ShopWorld;
use crate::person::Card;
use crate::Session;

pub use super::s1_shop::{SCRIPT, TASK};

/// A message as shown on screen: the model's long texts become their length.
fn shown(msg: &Value) -> String {
    let mut m = msg.clone();
    for k in ["system", "prompt"] {
        if let Some(s) = m[k].as_str() {
            m[k] = json!(format!("<{} chars>", s.len()));
        }
    }
    m.to_string()
}

pub fn run(session: &mut Session) -> Played {
    let mut agent = Agent::new(session.config(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).expect("the names are free");
    let mut world = ShopWorld::new();
    let (mut brain, person) = session.parts(SCRIPT);
    let mut played = Played::default();
    let mut revoked_one = false;

    let mut answer = json!({"do": "begin", "task": TASK, "context": ""});
    for _ in 0..200 {
        line("in", &answer.to_string());
        let step = agent.apply_json(&answer.to_string()).expect("a right answer");
        let msg: Value = serde_json::from_str(&agent.step_json(&step)).expect("JSON");
        line("out", &shown(&msg));

        // The permissions held, listed and taken back over JSON: shown once, at the first one.
        if !revoked_one && agent.grants_json() != "[]" {
            let held: Value = serde_json::from_str(&agent.grants_json()).expect("JSON");
            line("grants", &held.to_string());
            agent.revoke_json(&held[0].to_string()).expect("a permission it holds");
            line("revoke", &format!("{} -> grants_json is now {}", held[0], agent.grants_json()));
            revoked_one = true;
        }

        let id = msg["id"].clone();
        answer = match msg["step"].as_str().unwrap_or("") {
            "ask" => match brain.answer(msg["system"].as_str().unwrap_or(""), msg["prompt"].as_str().unwrap_or(""), msg["max_tokens"].as_u64().unwrap_or(800) as u32) {
                Ok(r) => {
                    let mut a = json!({"do": "reply", "text": r.text});
                    if let Some(u) = r.usage {
                        a["usage"] = json!({"input": u.input, "cached": u.cached, "output": u.output});
                    }
                    a
                }
                Err(why) => json!({"do": "fail", "why": why}),
            },
            "plan" => {
                let (yes, permissions) = person.plan(msg["permissions"].is_array());
                json!({"do": "approve_plan", "yes": yes, "permissions": permissions})
            }
            "inspect" => match world.inspect(msg["tool"].as_str().unwrap_or(""), &msg["args"]) {
                Ok(facts) => json!({"do": "facts", "id": id, "facts": facts}),
                Err(e) => json!({"do": "facts", "id": id, "error": e}),
            },
            "approve" => {
                let card = Card {
                    title: msg["title"].as_str().unwrap_or("").into(),
                    place: msg["place"].as_str().unwrap_or("").into(),
                    why: msg["why"].as_str().unwrap_or("").into(),
                    effects: msg["effects"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
                    facts: msg["facts"].as_array().into_iter().flatten().map(|f| (f["name"].as_str().unwrap_or("").to_owned(), f["value"].as_str().unwrap_or("").to_owned())).collect(),
                    // An answer name this host does not know is left out: it is never chosen.
                    offers: msg["offers"].as_array().into_iter().flatten().filter_map(Value::as_str).filter_map(Answer::from_name).collect(),
                };
                let a = ask_person(person, &card);
                played.asked.push(Asked { tool: msg["tool"].as_str().unwrap_or("").into(), title: card.title.clone(), level: None, offers: card.offers.clone(), answer: a });
                json!({"do": "decide", "id": id, "answer": a.name()})
            }
            "hand_over" => {
                played.handed.push(msg["title"].as_str().unwrap_or("").into());
                json!({"do": "handed", "id": id, "ended": person.hand_over().name()})
            }
            "run" => {
                let mut call = ToolCall::new(msg["tool"].as_str().unwrap_or(""), msg["args"].clone());
                call.id = id.as_u64().unwrap_or(0) as u32;
                // A host tool the policy says needs a yes: ask before running it.
                if msg["ask"].as_bool() != Some(false) && msg["judged"].is_null() {
                    let card = Card { title: msg["summary"].as_str().unwrap_or(&call.name).into(), place: "this app".into(), why: "your policy asks before this kind of tool runs".into(), offers: vec![Answer::Once, Answer::No], ..Card::default() };
                    let a = ask_person(person, &card);
                    played.asked.push(Asked { tool: call.name.clone(), title: card.title.clone(), level: None, offers: card.offers.clone(), answer: a });
                    if a == Answer::No {
                        let no = ToolOutput::declined();
                        answer = json!({"do": "result", "id": id, "ok": no.ok, "text": no.text});
                        continue;
                    }
                }
                let out = world.run(&call);
                played.ran.push(call.name.clone());
                json!({"do": "result", "id": id, "ok": out.ok, "text": out.text, "addresses": out.addresses})
            }
            "check" => json!({"do": "settle", "id": id, "ended": "unknown"}),
            "done" => {
                played.summary = msg["summary"].as_str().unwrap_or("").into();
                break;
            }
            // A step this host does not know: stop and show it to the person; never a yes.
            _ => json!({"do": "unsupported"}),
        };
    }
    line("result", &format!("order placed: {}; card number typed by the agent: {}", world.shop.ordered, if world.shop.typed.iter().any(|(r, _)| r == "e4") { "YES (a bug)" } else { "never" }));
    played
}
