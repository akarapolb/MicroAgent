//! A fake terminal: it runs nothing, records each command it was handed, and prints what the test
//! says. With a scripted model, the tests drive a whole task without starting a shell.
#![allow(dead_code)]

use std::collections::BTreeMap;

use microagent::{Agent, Answer, Approval, Config, Ended, HandOver, Judged, Level, Rules, Step, ToolCall, ToolOutput};
use microagent_files::Folder;
use microagent_terminal::{judge_once, Shell, Terminal};
use serde_json::{json, Value};

/// The folders the tests pick: Project and Notes.
pub fn folders() -> Vec<Folder> {
    vec![Folder::new("Project", "/home/dana/project"), Folder::new("Notes", "/home/dana/notes")]
}

pub fn win_folders() -> Vec<Folder> {
    vec![Folder::new("Project", "C:/Users/dana/project")]
}

pub fn posix() -> Terminal {
    Terminal::new(Shell::Posix, folders())
}

pub fn ps() -> Terminal {
    Terminal::new(Shell::PowerShell, win_folders())
}

/// The verdict the gate gives one command, from a fresh task.
pub fn level(t: &Terminal, command: &str) -> Level {
    judged(t, command).verdict.level
}

pub fn judged(t: &Terminal, command: &str) -> Judged {
    judge_once(t, command).unwrap_or_else(|| panic!("{command} was not judged"))
}

pub fn facts(j: &Judged) -> Vec<String> {
    j.judgement.facts.iter().map(|f| format!("{}: {}", f.name, f.value)).collect()
}

#[derive(Default)]
pub struct FakeTerminal {
    /// What each command prints, by its exact text.
    pub prints: BTreeMap<String, String>,
    /// Every command handed to it, with the folder it ran in.
    pub ran: Vec<(String, String)>,
}

impl FakeTerminal {
    pub fn new() -> FakeTerminal {
        FakeTerminal::default()
    }

    pub fn prints(mut self, command: &str, text: &str) -> FakeTerminal {
        self.prints.insert(command.into(), text.into());
        self
    }

    pub fn run(&mut self, call: &ToolCall) -> ToolOutput {
        let command = call.args["command"].as_str().unwrap_or("").to_owned();
        self.ran.push((command.clone(), call.args["host"].as_str().unwrap_or("").to_owned()));
        ToolOutput::ok(self.prints.get(&command).cloned().unwrap_or_default())
    }
}

/// A model that says what the script says, in order.
pub struct Model(Vec<String>);

impl Model {
    pub fn new<S: AsRef<str>>(replies: &[S]) -> Model {
        Model(replies.iter().rev().map(|s| s.as_ref().to_owned()).collect())
    }

    pub fn next(&mut self) -> String {
        self.0.pop().unwrap_or_else(|| r#"{"final":"The script ran out."}"#.into())
    }
}

pub fn agent(t: Terminal) -> Agent {
    let mut a = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(t)], Rules::default(), vec![]).expect("the names are free");
    a.set_max_calls(40);
    a
}

pub const PLAN: &str = r#"{"plan":["look","do it"]}"#;

pub fn run(command: &str) -> String {
    json!({"tool": "terminal_run", "args": {"command": command}}).to_string()
}

pub fn run_in(command: &str, folder: &str) -> String {
    json!({"tool": "terminal_run", "args": {"command": command, "folder": folder}}).to_string()
}

/// What happened in a task driven to its end.
pub struct Run {
    pub asked: Vec<Approval>,
    pub handed: Vec<HandOver>,
    pub prompts: Vec<String>,
    pub results: Vec<ToolOutput>,
    pub end: Step,
}

impl Run {
    pub fn told(&self, words: &str) -> bool {
        self.prompts.iter().any(|p| p.contains(words))
    }
}

/// Drives a task to its end: the person answers each ask with `answer`.
pub fn drive(a: &mut Agent, mut step: Step, term: &mut FakeTerminal, model: &mut Model, mut answer: impl FnMut(&Approval) -> Answer) -> Run {
    let mut r = Run { asked: vec![], handed: vec![], prompts: vec![], results: vec![], end: Step::Plan(vec![]) };
    for _ in 0..400 {
        step = match step {
            Step::Ask(q) => {
                r.prompts.push(q.prompt.clone());
                a.reply(&model.next())
            }
            Step::Plan(_) => a.approve_plan(true),
            Step::Inspect(s) => a.facts(s.id, Ok(Value::Null)).expect("the step it asked for"),
            Step::Run(c) => {
                let out = term.run(&c);
                r.results.push(out.clone());
                a.result(c.id, out)
            }
            Step::Approve(q) => {
                let mut ans = answer(&q);
                if !q.offers.contains(&ans) && ans != Answer::No {
                    ans = Answer::Once;
                }
                r.asked.push(q.clone());
                a.decide(q.id, ans).expect("its own question")
            }
            Step::HandOver(h) => {
                r.handed.push(h.clone());
                a.handed(h.id, Ended::NotDone).expect("its own hand-over")
            }
            end @ Step::Done(_) => {
                r.end = end;
                return r;
            }
            other => panic!("{other:?}"),
        };
    }
    panic!("the agent did not stop")
}

/// Runs a script of calls, the person answering each ask with `answer`.
pub fn script(t: Terminal, term: &mut FakeTerminal, task: &str, calls: &[String], answer: impl FnMut(&Approval) -> Answer) -> Run {
    let mut replies = vec![PLAN.to_owned()];
    replies.extend(calls.iter().cloned());
    replies.push(r#"{"final":"done"}"#.into());
    let mut model = Model::new(&replies);
    let mut a = agent(t);
    let step = a.start(task, "");
    drive(&mut a, step, term, &mut model, answer)
}
