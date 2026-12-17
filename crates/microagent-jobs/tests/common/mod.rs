//! A scripted model and a clock the tests move by hand.
#![allow(dead_code)]

use microagent::{Agent, Step};
use serde_json::{json, Value};

/// 2026-12-17 09:00 in Bangkok (02:00 UTC).
pub const START: u64 = 1_797_472_800_000;
pub const BANGKOK: i32 = 420;

/// A model that says what the script says, in order.
pub struct Model(Vec<String>);

impl Model {
    pub fn new<S: AsRef<str>>(replies: &[S]) -> Model {
        Model(replies.iter().rev().map(|s| s.as_ref().to_owned()).collect())
    }

    pub fn next(&mut self) -> String {
        self.0.pop().unwrap_or_else(|| r#"{"final":"The script ran out."}"#.into())
    }

    pub fn left(&self) -> usize {
        self.0.len()
    }
}

pub fn call(tool: &str, args: Value) -> String {
    json!({"tool": tool, "args": args}).to_string()
}

pub fn done(text: &str) -> String {
    json!({"final": text}).to_string()
}

/// Plays the model and approves plans until the agent hands over something else. Every prompt
/// the model was given is kept in `prompts`.
pub fn until_other(a: &mut Agent, mut step: Step, model: &mut Model, prompts: &mut Vec<String>) -> Step {
    for _ in 0..200 {
        step = match step {
            Step::Ask(r) => {
                prompts.push(r.prompt.clone());
                a.reply(&model.next())
            }
            Step::Plan(_) => a.approve_plan(true),
            other => return other,
        };
    }
    panic!("the agent did not stop")
}
