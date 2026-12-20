//! 8. The purchase over JSON.
//!
//! A host in another language (Python, Swift, JavaScript...) drives the agent with JSON text
//! only: `step_json` turns each step into a message, and `apply_json` takes the host's answer.
//! This is scenario 1 again, printed as the messages that go each way (`out` from the agent,
//! `in` from the host), through the runner in `wire.rs` that the web page uses too. The long
//! model texts are shortened on screen.
//!
//! The permissions the person gave are listed with `grants_json` and taken back with
//! `revoke_json`, in the same JSON as a plan's `permissions`. Taking one back changes no step.

use crate::drive::{line, Played};
use crate::setup::Setup;
use crate::wire::{person_answers, shown, Runner};
use crate::Session;

pub use super::s1_shop::{SCRIPT, TASK};

/// The same purchase as scenario 1.
pub fn setup() -> Setup {
    super::s1_shop::setup()
}

/// Prints a view's log, and returns what waits for the person.
fn print(view: &serde_json::Value) -> Option<serde_json::Value> {
    for e in view["log"].as_array().into_iter().flatten() {
        match e["dir"].as_str() {
            Some("note") => line("note", e["text"].as_str().unwrap_or("")),
            Some(dir) => line(dir, &shown(&e["msg"])),
            None => {}
        }
    }
    if let Some(e) = view["error"].as_str() {
        line("error", e);
    }
    view["waiting"].as_object().map(|_| view["waiting"].clone())
}

pub fn run(session: &mut Session) -> Played {
    let config = session.config();
    let (brain, person) = session.parts(SCRIPT);
    let mut runner = Runner::new(setup(), config, brain);
    let mut revoked_one = false;
    let mut view = runner.start();
    // Bounded: an answer the agent refuses comes back as an error with the same step waiting.
    for _ in 0..500 {
        let waiting = print(&view);
        // The permissions held, listed and taken back over JSON: shown once, at the first one.
        if !revoked_one && view["grants"].as_array().is_some_and(|g| !g.is_empty()) {
            line("grants", &view["grants"].to_string());
            revoked_one = true;
            view = runner.revoke(&view["grants"][0].to_string());
            continue;
        }
        let Some(msg) = waiting else { break };
        let answer = person_answers(person, &msg);
        view = runner.answer(&answer.to_string());
    }
    line("result", view["result"].as_str().unwrap_or(""));
    runner.played
}
