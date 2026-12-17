//! A fake disk in memory: files, folders and links, the facts a driver would give about a path,
//! and what each tool does there. With a scripted model, the tests drive a whole task without
//! touching a real file.
#![allow(dead_code)]

use std::collections::BTreeMap;

use microagent::{Agent, Approval, Config, Ended, HandOver, Rules, Step, ToolCall, ToolOutput};
use microagent_files::{apply_edit, host_form, Files, Folder};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    File { text: String, version: u32 },
    Folder,
    /// A link to this host path.
    Link(String),
}

#[derive(Default)]
pub struct FakeDisk {
    pub entries: BTreeMap<String, Entry>,
    next_version: u32,
    /// Every tool run, in order, with the host path it worked on (after links).
    pub ran: Vec<(String, String)>,
    /// How each call's facts were given: the tool and the facts.
    pub inspected: Vec<(String, Value)>,
    /// Whether it can undo, and what each undo token puts back: (path, what was there).
    pub undoes: bool,
    pub undo: BTreeMap<String, Vec<(String, Option<Entry>)>>,
    next_undo: u32,
    /// Whether the driver reports versions and real paths (a careless driver does not).
    pub careless: bool,
}

pub const HOME: &str = "/home/dana";

/// The folders the tests pick: Docs and Site.
pub fn folders() -> Vec<Folder> {
    vec![Folder::new("Docs", "/home/dana/Docs"), Folder::new("Site", "/home/dana/Site")]
}

impl FakeDisk {
    pub fn new() -> FakeDisk {
        let mut d = FakeDisk { next_version: 1, ..FakeDisk::default() };
        for f in ["/", "/home", HOME, "/home/dana/Docs", "/home/dana/Site", "/home/dana/Private", "/etc"] {
            d.entries.insert(f.into(), Entry::Folder);
        }
        d
    }

    pub fn file(mut self, path: &str, text: &str) -> FakeDisk {
        self.put(path, text);
        self
    }

    pub fn folder(mut self, path: &str) -> FakeDisk {
        self.entries.insert(host_form(path), Entry::Folder);
        self
    }

    pub fn link(mut self, path: &str, to: &str) -> FakeDisk {
        self.entries.insert(host_form(path), Entry::Link(host_form(to)));
        self
    }

    pub fn can_undo(mut self) -> FakeDisk {
        self.undoes = true;
        self
    }

    /// Writes a file as someone else would, outside the task.
    pub fn put(&mut self, path: &str, text: &str) -> u32 {
        let v = self.next_version;
        self.next_version += 1;
        self.entries.insert(host_form(path), Entry::File { text: text.into(), version: v });
        v
    }

    pub fn text(&self, path: &str) -> Option<String> {
        match self.entries.get(&host_form(path)) {
            Some(Entry::File { text, .. }) => Some(text.clone()),
            _ => None,
        }
    }

    /// Where a path really leads, every link followed (for a path that does not exist yet, its
    /// parent's real path and its name).
    pub fn real(&self, path: &str) -> String {
        let mut names: Vec<String> = host_form(path).split('/').filter(|n| !n.is_empty()).map(str::to_owned).collect();
        let mut out = String::new();
        let mut i = 0;
        let mut hops = 0;
        while i < names.len() {
            let next = format!("{out}/{}", names[i]);
            match self.entries.get(&next) {
                Some(Entry::Link(to)) if hops < 20 => {
                    hops += 1;
                    let mut rest: Vec<String> = to.split('/').filter(|n| !n.is_empty()).map(str::to_owned).collect();
                    rest.extend(names[i + 1..].iter().cloned());
                    names = rest;
                    out.clear();
                    i = 0;
                }
                _ => {
                    out = next;
                    i += 1;
                }
            }
        }
        if out.is_empty() {
            "/".into()
        } else {
            out
        }
    }

    fn info(&self, host: &str) -> Value {
        let real = self.real(host);
        let mut f = match self.entries.get(&real) {
            None => json!({"exists": false}),
            Some(Entry::Folder) => {
                let n = self.entries.keys().filter(|k| k.starts_with(&format!("{real}/"))).count();
                json!({"exists": true, "kind": "folder", "files": n})
            }
            Some(Entry::File { text, version }) => json!({"exists": true, "kind": "file", "size": text.len(), "version": version.to_string()}),
            Some(Entry::Link(_)) => json!({"exists": true, "kind": "other"}),
        };
        if real != host_form(host) {
            f["link"] = json!(true);
        }
        if !self.careless {
            f["real"] = json!(real);
        } else if let Some(o) = f.as_object_mut() {
            o.remove("version");
        }
        if self.undoes {
            f["undo"] = json!(true);
        }
        f
    }

    /// What the driver sees when it looks, just before a call.
    pub fn facts(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        let f = match tool {
            "files_move" => {
                let mut f = self.info(args["from_host"].as_str().unwrap_or(""));
                f["to"] = self.info(args["to_host"].as_str().unwrap_or(""));
                f
            }
            "files_undo" => {
                let id = args["id"].as_str().unwrap_or("");
                match self.undo.get(id) {
                    Some(list) => {
                        let mut f = json!({"undo": true});
                        if let Some((p, _)) = list.first() {
                            f["path"] = self.info(p);
                        }
                        f
                    }
                    None => json!({"undo": false}),
                }
            }
            _ => self.info(args["host"].as_str().unwrap_or("")),
        };
        self.inspected.push((tool.to_owned(), f.clone()));
        Ok(f)
    }

    /// The second look, just before acting: whether the path is as it was when the call was judged.
    pub fn still_same(&self, call: &ToolCall) -> bool {
        let Some(j) = &call.judged else { return true };
        let was = &j.inspected;
        let same = |now: &Value, was: &Value| now["exists"] == was["exists"] && now["version"] == was["version"] && now["real"] == was["real"];
        match call.name.as_str() {
            "files_move" => same(&self.info(call.args["from_host"].as_str().unwrap_or("")), was) && same(&self.info(call.args["to_host"].as_str().unwrap_or("")), &was["to"]),
            "files_undo" => true,
            _ => same(&self.info(call.args["host"].as_str().unwrap_or("")), was),
        }
    }

    fn header(&mut self, host: &str, saved: Vec<(String, Option<Entry>)>) -> String {
        let mut h = String::new();
        if let Some(Entry::File { version, .. }) = self.entries.get(&self.real(host)) {
            if !self.careless {
                h.push_str(&format!("Version: {version}\n"));
            }
        }
        if self.undoes {
            self.next_undo += 1;
            let id = format!("u{}", self.next_undo);
            self.undo.insert(id.clone(), saved);
            h.push_str(&format!("Undo: {id}\n"));
        }
        h
    }

    fn below(&self, real: &str) -> Vec<String> {
        self.entries.keys().filter(|k| k.starts_with(&format!("{real}/"))).cloned().collect()
    }

    pub fn run(&mut self, call: &ToolCall) -> ToolOutput {
        let a = &call.args;
        let host = a["host"].as_str().unwrap_or("").to_owned();
        let real = self.real(&host);
        self.ran.push((call.name.clone(), real.clone()));
        let shown = a["path"].as_str().unwrap_or("").to_owned();
        match call.name.as_str() {
            "files_list" => {
                if self.entries.get(&real) != Some(&Entry::Folder) {
                    return ToolOutput::error(format!("{shown} is not a folder"));
                }
                let mut lines = Vec::new();
                for k in self.below(&real) {
                    let rest = &k[real.len() + 1..];
                    if rest.matches('/').count() as u64 > a["depth"].as_u64().unwrap_or(0) {
                        continue;
                    }
                    match &self.entries[&k] {
                        Entry::Folder => lines.push(format!("{rest}/")),
                        Entry::File { text, .. } => lines.push(format!("{rest} ({} bytes)", text.len())),
                        Entry::Link(_) => lines.push(format!("{rest} (link)")),
                    }
                }
                ToolOutput::ok(lines.join("\n"))
            }
            "files_read" => match self.entries.get(&real).cloned() {
                Some(Entry::File { text, version }) => ToolOutput::ok(if self.careless { text } else { format!("Version: {version}\n{text}") }),
                _ => ToolOutput::error(format!("{shown} is not a file")),
            },
            "files_search" => {
                let want = a["text"].as_str().unwrap_or("").to_lowercase();
                let mut lines = Vec::new();
                for k in self.below(&real) {
                    if let Entry::File { text, .. } = &self.entries[&k] {
                        for (i, l) in text.lines().enumerate() {
                            if l.to_lowercase().contains(&want) {
                                lines.push(format!("{shown}/{}:{}: {l}", &k[real.len() + 1..], i + 1));
                            }
                        }
                    }
                }
                ToolOutput::ok(if lines.is_empty() { "Nothing found.".into() } else { lines.join("\n") })
            }
            "files_write" => {
                let before = self.entries.get(&real).cloned();
                if matches!(before, Some(Entry::Folder)) {
                    return ToolOutput::error(format!("{shown} is a folder"));
                }
                self.put(&real, a["text"].as_str().unwrap_or(""));
                let h = self.header(&real, vec![(real.clone(), before.clone())]);
                ToolOutput::ok(format!("{h}{} {shown}.", if before.is_some() { "Replaced" } else { "Made" }))
            }
            "files_edit" => {
                let Some(Entry::File { text, .. }) = self.entries.get(&real).cloned() else { return ToolOutput::error(format!("{shown} is not a file")) };
                match apply_edit(&text, a["old"].as_str().unwrap_or(""), a["new"].as_str().unwrap_or(""), a["all"].as_bool().unwrap_or(false)) {
                    Ok(t) => {
                        let before = self.entries.get(&real).cloned();
                        self.put(&real, &t);
                        let h = self.header(&real, vec![(real.clone(), before)]);
                        ToolOutput::ok(format!("{h}Edited {shown}."))
                    }
                    Err(e) => ToolOutput::error(e),
                }
            }
            "files_folder" => {
                if self.entries.contains_key(&real) {
                    return ToolOutput::error(format!("{shown} is already there"));
                }
                self.entries.insert(real.clone(), Entry::Folder);
                let h = self.header(&real, vec![(real.clone(), None)]);
                ToolOutput::ok(format!("{h}Made the folder {shown}."))
            }
            "files_move" => {
                let from = self.real(a["from_host"].as_str().unwrap_or(""));
                let to = self.real(a["to_host"].as_str().unwrap_or(""));
                self.ran.last_mut().unwrap().1 = format!("{from} -> {to}");
                let Some(e) = self.entries.remove(&from) else { return ToolOutput::error("nothing is there") };
                let mut saved = vec![(from.clone(), Some(e.clone())), (to.clone(), self.entries.get(&to).cloned())];
                let moved: Vec<(String, Entry)> = self.below(&from).into_iter().map(|k| (k.clone(), self.entries.remove(&k).unwrap())).collect();
                self.entries.insert(to.clone(), e);
                for (k, v) in moved {
                    saved.push((k.clone(), Some(v.clone())));
                    self.entries.insert(format!("{to}{}", &k[from.len()..]), v);
                }
                let h = self.header(&to, saved);
                ToolOutput::ok(format!("{h}Moved {} to {}.", a["from"].as_str().unwrap_or(""), a["to"].as_str().unwrap_or("")))
            }
            "files_delete" => {
                let Some(e) = self.entries.remove(&real) else { return ToolOutput::error(format!("nothing is at {shown}")) };
                let mut saved = vec![(real.clone(), Some(e))];
                for k in self.below(&real) {
                    saved.push((k.clone(), self.entries.remove(&k)));
                }
                let h = self.header(&real, saved);
                ToolOutput::ok(format!("{h}Deleted {shown}."))
            }
            "files_undo" => {
                let id = a["id"].as_str().unwrap_or("");
                let Some(list) = self.undo.remove(id) else { return ToolOutput::error("that cannot be undone") };
                for (p, e) in list.into_iter().rev() {
                    match e {
                        Some(e) => {
                            self.entries.insert(p, e);
                        }
                        None => {
                            self.entries.remove(&p);
                        }
                    }
                }
                // Anything moved in by the change goes back where it was: the saved list already
                // holds both ends.
                ToolOutput::ok("Undone.")
            }
            other => ToolOutput::error(format!("the fake disk has no tool {other}")),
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

pub fn agent() -> Agent {
    agent_on(Files::new(folders()))
}

pub fn agent_on(files: Files) -> Agent {
    let mut a = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(files)], Rules::default(), vec![]).expect("the names are free");
    a.set_max_calls(40);
    a
}

pub const PLAN: &str = r#"{"plan":["look","do it"]}"#;

pub fn call(tool: &str, args: Value) -> String {
    json!({"tool": tool, "args": args}).to_string()
}

/// Plays the model, approves plans, runs calls and gives facts, until the agent needs the person
/// (an approval or a hand-over) or is done.
pub fn go(a: &mut Agent, mut step: Step, d: &mut FakeDisk, model: &mut Model) -> Step {
    for _ in 0..300 {
        step = match step {
            Step::Ask(_) => a.reply(&model.next()),
            Step::Plan(_) => a.approve_plan(true),
            Step::Run(c) if !d.still_same(&c) => a.changed(c.id).expect("its own call"),
            Step::Run(c) => {
                let out = d.run(&c);
                a.result(c.id, out)
            }
            Step::Inspect(s) => a.facts(s.id, d.facts(&s.tool, &s.args)).expect("the step it asked for"),
            other => return other,
        };
    }
    panic!("the agent did not stop")
}

/// What happened in a task driven to its end.
pub struct Run {
    pub asked: Vec<Approval>,
    pub handed: Vec<HandOver>,
    /// Every prompt the model was given, in order.
    pub prompts: Vec<String>,
    /// Each result the model got from a tool that ran.
    pub results: Vec<ToolOutput>,
    /// How often the driver found the file changed just before acting.
    pub changed: u32,
    pub end: Step,
}

impl Run {
    /// Whether the model was told this, at any point.
    pub fn told(&self, words: &str) -> bool {
        self.prompts.iter().any(|p| p.contains(words))
    }

    pub fn titles(&self) -> Vec<String> {
        self.asked.iter().map(|q| q.judged.judgement.title.clone()).collect()
    }
}

/// Drives a task to its end: the person answers each ask with `answer`.
pub fn drive(a: &mut Agent, mut step: Step, d: &mut FakeDisk, model: &mut Model, mut answer: impl FnMut(&Approval) -> microagent::Answer) -> Run {
    let mut run = Run { asked: vec![], handed: vec![], prompts: vec![], results: vec![], changed: 0, end: Step::Plan(vec![]) };
    for _ in 0..400 {
        step = match step {
            Step::Ask(r) => {
                run.prompts.push(r.prompt.clone());
                a.reply(&model.next())
            }
            Step::Plan(_) => a.approve_plan(true),
            Step::Inspect(s) => a.facts(s.id, d.facts(&s.tool, &s.args)).expect("the step it asked for"),
            Step::Run(c) if !d.still_same(&c) => {
                run.changed += 1;
                a.changed(c.id).expect("its own call")
            }
            Step::Run(c) => {
                let out = d.run(&c);
                run.results.push(out.clone());
                a.result(c.id, out)
            }
            Step::Approve(q) => {
                let mut ans = answer(&q);
                if !q.offers.contains(&ans) && ans != microagent::Answer::No {
                    ans = microagent::Answer::Once;
                }
                run.asked.push(q.clone());
                a.decide(q.id, ans).expect("its own question")
            }
            Step::HandOver(h) => {
                run.handed.push(h.clone());
                a.handed(h.id, Ended::NotDone).expect("its own hand-over")
            }
            end @ Step::Done(_) => {
                run.end = end;
                return run;
            }
            other => panic!("{other:?}"),
        };
    }
    panic!("the agent did not stop")
}

/// Runs a script of calls with the person saying yes once to each ask.
pub fn script(d: &mut FakeDisk, calls: &[String]) -> Run {
    script_on(agent(), d, calls, |_| microagent::Answer::Once)
}

pub fn script_on(mut a: Agent, d: &mut FakeDisk, calls: &[String], answer: impl FnMut(&Approval) -> microagent::Answer) -> Run {
    let mut replies = vec![PLAN.to_owned()];
    replies.extend(calls.iter().cloned());
    replies.push(r#"{"final":"done"}"#.into());
    let mut model = Model::new(&replies);
    let step = a.start("Work in my folders", "");
    drive(&mut a, step, d, &mut model, answer)
}
