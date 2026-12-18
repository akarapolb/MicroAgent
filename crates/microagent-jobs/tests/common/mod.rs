//! A scripted model and a clock the tests move by hand.
#![allow(dead_code)]

#[path = "../../../microagent-files/tests/fake/mod.rs"]
pub mod fake;

use fake::FakeDisk;
use microagent::{Agent, Step, ToolCall, ToolOutput};
use microagent_jobs::nobody_there;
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

/// Drives a run with nobody there, on the fake disk: plays the model, gives facts, carries out
/// allowed calls (the host's own tools through `host`), and stops at the first step that needs the
/// person, or at the end.
pub fn alone(a: &mut Agent, step: Step, d: &mut FakeDisk, model: &mut Model, prompts: &mut Vec<String>, host: &mut dyn FnMut(&ToolCall) -> ToolOutput) -> Step {
    alone_seen(a, step, d, model, prompts, host, &mut |_| {})
}

/// As [`alone`], showing each step to `seen` first (as a host shows it to `Book::note`).
pub fn alone_seen(a: &mut Agent, mut step: Step, d: &mut FakeDisk, model: &mut Model, prompts: &mut Vec<String>, host: &mut dyn FnMut(&ToolCall) -> ToolOutput, seen: &mut dyn FnMut(&Step)) -> Step {
    for _ in 0..300 {
        seen(&step);
        if nobody_there(&step).is_some() {
            return step;
        }
        step = match step {
            Step::Ask(r) => {
                prompts.push(r.prompt.clone());
                a.reply(&model.next())
            }
            Step::Inspect(s) => a.facts(s.id, d.facts(&s.tool, &s.args)).expect("the step it asked for"),
            Step::Run(c) if c.from_extension() && !d.still_same(&c) => a.changed(c.id).expect("its own call"),
            Step::Run(c) if c.from_extension() => {
                let out = d.run(&c);
                a.result(c.id, out)
            }
            Step::Run(c) => {
                let out = host(&c);
                a.result(c.id, out)
            }
            other => return other,
        };
    }
    panic!("the agent did not stop")
}

/// A host with no tools of its own.
pub fn no_tools(c: &ToolCall) -> ToolOutput {
    ToolOutput::error(format!("no tool {}", c.name))
}
