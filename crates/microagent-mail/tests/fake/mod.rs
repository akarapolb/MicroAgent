//! A fake mailbox in memory: mails, the facts a driver would give about one, and what each tool
//! does there. Nothing is ever sent: a send is only recorded.
#![allow(dead_code)]

use microagent::{Agent, Answer, Approval, Config, Ended, HandOver, Rules, Step, ToolCall, ToolOutput};
use microagent_files::Folder;
use microagent_mail::Mail;
use serde_json::{json, Value};

pub const ME: &str = "dana@example.com";

pub fn folders() -> Vec<Folder> {
    vec![Folder::new("Documents", "/home/dana/Documents")]
}

pub fn mail() -> Mail {
    Mail::new(ME, folders())
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub text: String,
    pub attachments: Vec<String>,
    pub mbox: String,
    pub read: bool,
}

#[derive(Default)]
pub struct FakeMailbox {
    pub mails: Vec<Entry>,
    /// Every mail that would have left, as the arguments the driver got.
    pub sent: Vec<(String, Value)>,
    pub drafts: Vec<Value>,
    pub deleted: Vec<String>,
    /// Every tool run, in order.
    pub ran: Vec<String>,
    /// Whether the driver leaves out who a mail is from (a careless one).
    pub no_sender: bool,
}

impl FakeMailbox {
    pub fn new() -> FakeMailbox {
        FakeMailbox::default()
    }

    pub fn with(mut self, id: &str, from: &str, subject: &str, text: &str) -> FakeMailbox {
        self.mails.push(Entry { id: id.into(), from: from.into(), to: vec![ME.into()], cc: vec![], subject: subject.into(), text: text.into(), attachments: vec![], mbox: "Inbox".into(), read: false });
        self
    }

    fn find(&self, id: &str) -> Option<&Entry> {
        self.mails.iter().find(|m| m.id == id)
    }

    pub fn facts(&self, _tool: &str, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().unwrap_or("");
        let mut f = self.mail_facts(id);
        // Each file to attach, as it is on the computer: the fake has no links.
        let attached: Vec<Value> = args["attach"].as_array().into_iter().flatten().map(|a| json!({"real": a["host"], "bytes": 120})).collect();
        if !attached.is_empty() {
            f["attached"] = json!(attached);
        }
        Ok(f)
    }

    fn mail_facts(&self, id: &str) -> Value {
        match self.find(id) {
            None => json!({"exists": false}),
            Some(m) => {
                let mut f = json!({"exists": true, "to": m.to, "cc": m.cc, "subject": m.subject, "date": "2026-12-18 09:00", "box": m.mbox, "attachments": m.attachments});
                if !self.no_sender {
                    f["from"] = json!(m.from);
                }
                f
            }
        }
    }

    pub fn run(&mut self, call: &ToolCall) -> ToolOutput {
        let a = &call.args;
        self.ran.push(call.name.clone());
        let id = a["id"].as_str().unwrap_or("").to_owned();
        match call.name.as_str() {
            "mail_list" => {
                let b = a["box"].as_str().unwrap_or("Inbox");
                let lines: Vec<String> = self.mails.iter().filter(|m| m.mbox == b).map(|m| format!("{} | {} | {}", m.id, m.from, m.subject)).collect();
                ToolOutput::ok(lines.join("\n"))
            }
            "mail_read" => match self.mails.iter_mut().find(|m| m.id == id) {
                Some(m) => {
                    m.read = true;
                    ToolOutput::ok(format!("From: {}\nSubject: {}\n\n{}", m.from, m.subject, m.text))
                }
                None => ToolOutput::error("no such mail"),
            },
            "mail_draft" => {
                self.drafts.push(a.clone());
                ToolOutput::ok("Saved as a draft.")
            }
            "mail_send" | "mail_reply" | "mail_forward" => {
                self.sent.push((call.name.clone(), a.clone()));
                ToolOutput::ok("Sent.")
            }
            "mail_mark" => {
                if let Some(m) = self.mails.iter_mut().find(|m| m.id == id) {
                    m.read = a["read"].as_bool().unwrap_or(true);
                }
                ToolOutput::ok("Marked.")
            }
            "mail_move" => {
                if let Some(m) = self.mails.iter_mut().find(|m| m.id == id) {
                    m.mbox = a["box"].as_str().unwrap_or("").into();
                }
                ToolOutput::ok("Moved.")
            }
            "mail_delete" => {
                self.mails.retain(|m| m.id != id);
                self.deleted.push(id);
                ToolOutput::ok("Deleted.")
            }
            other => ToolOutput::error(format!("the fake mailbox has no tool {other}")),
        }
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

pub fn agent(m: Mail) -> Agent {
    let mut a = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(m)], Rules::default(), vec![]).expect("the names are free");
    a.set_max_calls(40);
    a
}

pub const PLAN: &str = r#"{"plan":["read","answer"]}"#;

pub fn call(tool: &str, args: Value) -> String {
    json!({"tool": tool, "args": args}).to_string()
}

pub struct Run {
    pub asked: Vec<Approval>,
    pub handed: Vec<HandOver>,
    pub prompts: Vec<String>,
    pub end: Step,
}

impl Run {
    pub fn told(&self, words: &str) -> bool {
        self.prompts.iter().any(|p| p.contains(words))
    }

    pub fn facts(&self, i: usize) -> Vec<String> {
        self.asked[i].judged.judgement.facts.iter().map(|f| format!("{}: {}", f.name, f.value)).collect()
    }
}

pub fn drive(a: &mut Agent, mut step: Step, b: &mut FakeMailbox, model: &mut Model, mut answer: impl FnMut(&Approval) -> Answer) -> Run {
    let mut r = Run { asked: vec![], handed: vec![], prompts: vec![], end: Step::Plan(vec![]) };
    for _ in 0..400 {
        step = match step {
            Step::Ask(q) => {
                r.prompts.push(q.prompt.clone());
                a.reply(&model.next())
            }
            Step::Plan(_) => a.approve_plan(true),
            Step::Inspect(s) => a.facts(s.id, b.facts(&s.tool, &s.args)).expect("the step it asked for"),
            Step::Run(c) => {
                let out = b.run(&c);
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

/// Runs a script of calls for a task, with a context, the person answering each ask with `answer`.
pub fn script(m: Mail, b: &mut FakeMailbox, task: &str, context: &str, calls: &[String], answer: impl FnMut(&Approval) -> Answer) -> Run {
    let mut replies = vec![PLAN.to_owned()];
    replies.extend(calls.iter().cloned());
    replies.push(r#"{"final":"done"}"#.into());
    let mut model = Model::new(&replies);
    let mut a = agent(m);
    let step = a.start(task, context);
    drive(&mut a, step, b, &mut model, answer)
}
