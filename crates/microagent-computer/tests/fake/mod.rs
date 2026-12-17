//! A fake screen: a few apps, each with a window of controls as UI Automation would name them,
//! the facts a driver would give about them, and what each tool does there. With a scripted
//! model, the tests drive a whole task without a real screen.
#![allow(dead_code)]

use std::collections::BTreeMap;

use microagent::{Agent, Attachment, Config, Rules, Step, ToolCall, ToolOutput};
use microagent_computer::Computer;
use serde_json::{json, Value};

/// What clicking a control does.
#[derive(Clone, Debug)]
pub enum Does {
    Nothing,
    /// Opens this dialog in the app.
    Dialog(Win),
    /// Saves the open file.
    Save,
    /// Writes this file (a Save As dialog's Save), and closes the dialog.
    Write(String),
    /// Deletes what is selected.
    Delete,
    /// Sends or shares something.
    Send,
    /// Closes the dialog.
    Close,
}

#[derive(Clone, Debug)]
pub struct Ctl {
    pub id: String,
    /// The facts the driver gives about it (name, role, …).
    pub facts: Value,
    /// Where it is in the picture: left, top, right, bottom.
    pub rect: (i64, i64, i64, i64),
    pub does: Does,
}

pub fn ctl(id: &str, facts: Value, rect: (i64, i64, i64, i64), does: Does) -> Ctl {
    Ctl { id: id.into(), facts, rect, does }
}

#[derive(Clone, Debug, Default)]
pub struct Win {
    pub title: String,
    /// For a dialog: its words.
    pub text: String,
    pub controls: Vec<Ctl>,
    /// Facts beside its title: for a window `selection`; for a dialog `kind`, `default`, `file`, `exists`
    pub extra: Value,
}

pub fn win(title: &str, controls: Vec<Ctl>) -> Win {
    Win { title: title.into(), text: String::new(), controls, extra: json!({}) }
}

pub fn dialog(title: &str, text: &str, controls: Vec<Ctl>) -> Win {
    Win { title: title.into(), text: text.into(), controls, extra: json!({}) }
}

#[derive(Clone, Debug)]
pub struct App {
    pub win: Win,
    /// A dialog of the app that is open.
    pub dialog: Option<Win>,
    /// The control with the keyboard, by id.
    pub focus: Option<String>,
}

#[derive(Default)]
pub struct FakeScreen {
    pub apps: BTreeMap<String, App>,
    pub front: String,
    /// Every tool run, in order.
    pub ran: Vec<String>,
    pub clicked: Vec<String>,
    pub typed: Vec<(String, String)>,
    pub keys: Vec<String>,
    pub saved: Vec<String>,
    pub written: Vec<String>,
    pub deleted: Vec<String>,
    pub sent: u32,
    pub shots: u32,
    /// How each call's facts were given: the tool and the facts.
    pub inspected: Vec<(String, Value)>,
    /// A dialog that opens in this app just after the driver next looks: the window changes
    /// between the judgement and the click.
    pub pop_up: Option<(String, Win)>,
}

impl FakeScreen {
    pub fn new() -> FakeScreen {
        FakeScreen::default()
    }

    pub fn with(mut self, app: &str, w: Win) -> FakeScreen {
        self.apps.insert(app.into(), App { win: w, dialog: None, focus: None });
        if self.front.is_empty() {
            self.front = app.into();
        }
        self
    }

    pub fn focus(mut self, app: &str, id: &str) -> FakeScreen {
        self.apps.get_mut(app).expect("an app").focus = Some(id.into());
        self
    }

    fn app_of(&self, args: &Value) -> String {
        args["app"].as_str().map(str::to_owned).unwrap_or_else(|| self.front.clone())
    }

    /// The controls a call can reach: the dialog's first, then the window's.
    fn reachable(app: &App) -> Vec<(&Ctl, bool)> {
        let mut out: Vec<(&Ctl, bool)> = app.dialog.iter().flat_map(|d| d.controls.iter().map(|c| (c, true))).collect();
        out.extend(app.win.controls.iter().map(|c| (c, false)));
        out
    }

    fn ctl_facts(c: &Ctl, in_dialog: bool) -> Value {
        let mut f = c.facts.clone();
        f["id"] = json!(c.id);
        if in_dialog {
            f["inDialog"] = json!(true);
        }
        f
    }

    fn by_name<'a>(app: &'a App, name: &str) -> Option<(&'a Ctl, bool)> {
        Self::reachable(app).into_iter().find(|(c, _)| c.facts["name"].as_str() == Some(name))
    }

    fn at_point(app: &App, x: i64, y: i64) -> Option<(&Ctl, bool)> {
        Self::reachable(app).into_iter().find(|(c, _)| x >= c.rect.0 && x < c.rect.2 && y >= c.rect.1 && y < c.rect.3)
    }

    fn focused(app: &App) -> Option<(&Ctl, bool)> {
        let id = app.focus.as_deref()?;
        Self::reachable(app).into_iter().find(|(c, _)| c.id == id)
    }

    /// What the driver sees when it looks, just before a call, without counting it.
    pub fn look(&self, tool: &str, args: &Value) -> Result<Value, String> {
        if tool == "computer_apps" || tool == "computer_wait" {
            return Ok(json!({}));
        }
        let name = self.app_of(args);
        let Some(app) = self.apps.get(&name) else {
            return if tool == "computer_open_app" { Ok(json!({"app": name})) } else { Err(format!("no app {name} is open")) };
        };
        let mut f = json!({"app": name, "window": app.win.title});
        if let Some(o) = app.win.extra.as_object() {
            for (k, v) in o {
                f[k] = v.clone();
            }
        }
        if let Some(d) = &app.dialog {
            // A dialog carries its own facts: its kind, its default button, the file it would write.
            let mut dl = json!({"title": d.title, "text": d.text});
            if let Some(o) = d.extra.as_object() {
                for (k, v) in o {
                    dl[k] = v.clone();
                }
            }
            f["dialog"] = dl;
        }
        let control = match tool {
            "computer_click_control" => {
                let n = args["control"].as_str().unwrap_or("");
                Some(Self::by_name(app, n).ok_or_else(|| format!("no control named {n} in {name}"))?)
            }
            t if microagent_computer::POINTERS.contains(&t) => {
                let (x, y) = (args["x"].as_i64().unwrap_or(-1), args["y"].as_i64().unwrap_or(-1));
                f["point"] = json!({"x": x, "y": y});
                Self::at_point(app, x, y)
            }
            "computer_type" | "computer_key" => Self::focused(app),
            "computer_steps" => {
                let mut steps = Vec::new();
                for s in args["steps"].as_array().into_iter().flatten() {
                    let c = match s["do"].as_str() {
                        Some("click_control") => Self::by_name(app, s["control"].as_str().unwrap_or("")),
                        Some("type") | Some("key") => Self::focused(app),
                        _ => None,
                    };
                    steps.push(c.map_or(json!({}), |(c, d)| json!({"control": Self::ctl_facts(c, d)})));
                }
                f["steps"] = json!(steps);
                None
            }
            _ => None,
        };
        if let Some((c, d)) = control {
            f["control"] = Self::ctl_facts(c, d);
        }
        Ok(f)
    }

    /// What the driver gives for an `Inspect`: it looks, and the window may change right after.
    pub fn facts(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        let f = self.look(tool, args)?;
        self.inspected.push((tool.to_owned(), f.clone()));
        if let Some((app, d)) = self.pop_up.take() {
            self.apps.get_mut(&app).expect("an app").dialog = Some(d);
        }
        Ok(f)
    }

    fn picture(&mut self, app: &str) -> ToolOutput {
        let Some(a) = self.apps.get(app) else { return ToolOutput::error(format!("no app {app} is open")) };
        let mut text = format!("{app}: {}", a.win.title);
        if let Some(d) = &a.dialog {
            text.push_str(&format!("\nDialog \"{}\": {}", d.title, d.text));
        }
        for (c, _) in Self::reachable(a) {
            text.push_str(&format!("\n[{}] {} \"{}\"", c.id, c.facts["role"].as_str().unwrap_or("control"), c.facts["name"].as_str().unwrap_or("")));
        }
        ToolOutput::ok(text).with_pictures(vec![Attachment { name: format!("{app}.png"), mime: "image/png".into(), data: format!("PIXELS-OF-{app}") }])
    }

    fn press(&mut self, app: &str, c: &Ctl) {
        self.clicked.push(c.facts["name"].as_str().unwrap_or("").to_owned());
        let a = self.apps.get_mut(app).expect("an app");
        match &c.does {
            Does::Nothing => {}
            Does::Dialog(d) => a.dialog = Some(d.clone()),
            Does::Save => self.saved.push(a.win.title.clone()),
            Does::Write(file) => {
                self.written.push(file.clone());
                a.dialog = None;
            }
            Does::Delete => {
                let sel = a.win.extra["selection"]["items"].as_array().cloned().unwrap_or_default();
                self.deleted.extend(sel.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                a.dialog = None;
            }
            Does::Send => self.sent += 1,
            Does::Close => a.dialog = None,
        }
        let role = c.facts["role"].as_str().unwrap_or("");
        if matches!(role, "edit" | "document" | "dataitem" | "listitem") {
            a.focus = Some(c.id.clone());
        }
    }

    pub fn run(&mut self, call: &ToolCall) -> ToolOutput {
        self.ran.push(call.name.clone());
        let a = &call.args;
        let app = self.app_of(a);
        match call.name.as_str() {
            "computer_apps" => ToolOutput::ok(self.apps.iter().map(|(n, a)| format!("{n}: {}", a.win.title)).collect::<Vec<_>>().join("\n")),
            "computer_open_app" => {
                if !self.apps.contains_key(&app) {
                    return ToolOutput::error(format!("no app {app} on this computer"));
                }
                self.front = app.clone();
                self.picture(&app)
            }
            "computer_screenshot" => {
                self.shots += 1;
                self.picture(&app)
            }
            "computer_scroll" | "computer_wait" | "computer_move" => ToolOutput::ok("Done."),
            "computer_click_control" | "computer_click" | "computer_double_click" | "computer_right_click" => {
                let found = {
                    let Some(ap) = self.apps.get(&app) else { return ToolOutput::error("no such app") };
                    match call.name.as_str() {
                        "computer_click_control" => Self::by_name(ap, a["control"].as_str().unwrap_or("")),
                        _ => Self::at_point(ap, a["x"].as_i64().unwrap_or(-1), a["y"].as_i64().unwrap_or(-1)),
                    }
                    .map(|(c, _)| c.clone())
                };
                if let Some(c) = found {
                    self.press(&app, &c);
                }
                self.picture(&app)
            }
            "computer_type" => {
                let to = self.apps.get(&app).and_then(|a| a.focus.clone()).unwrap_or_default();
                self.typed.push((to, a["text"].as_str().unwrap_or("").into()));
                self.picture(&app)
            }
            "computer_key" => {
                let k = a["key"].as_str().unwrap_or("").to_owned();
                self.keys.push(k.clone());
                self.key(&app, &k);
                self.picture(&app)
            }
            "computer_steps" => {
                for s in a["steps"].as_array().cloned().unwrap_or_default() {
                    match s["do"].as_str() {
                        Some("click_control") => {
                            let c = self.apps.get(&app).and_then(|ap| Self::by_name(ap, s["control"].as_str().unwrap_or(""))).map(|(c, _)| c.clone());
                            match c {
                                Some(c) => self.press(&app, &c),
                                None => return ToolOutput::error("no such control"),
                            }
                        }
                        Some("type") => {
                            let to = self.apps.get(&app).and_then(|a| a.focus.clone()).unwrap_or_default();
                            self.typed.push((to, s["text"].as_str().unwrap_or("").into()));
                        }
                        Some("key") => {
                            let k = s["key"].as_str().unwrap_or("").to_owned();
                            self.keys.push(k.clone());
                            self.key(&app, &k);
                        }
                        _ => {}
                    }
                }
                self.picture(&app)
            }
            other => ToolOutput::error(format!("the fake screen has no tool {other}")),
        }
    }

    fn key(&mut self, app: &str, k: &str) {
        let Some(a) = self.apps.get(app) else { return };
        match k {
            "ctrl+s" => self.saved.push(a.win.title.clone()),
            "delete" | "shift+delete" if a.win.extra["selection"]["kind"] == "files" => {
                let sel = a.win.extra["selection"]["items"].as_array().cloned().unwrap_or_default();
                self.deleted.extend(sel.iter().filter_map(|v| v.as_str().map(str::to_owned)));
            }
            "enter" => {
                // Enter presses the dialog's default button.
                let default = a.dialog.as_ref().and_then(|d| d.extra["default"].as_str().map(str::to_owned));
                if let Some(name) = default {
                    if let Some((c, _)) = Self::by_name(a, &name) {
                        let c = c.clone();
                        self.press(app, &c);
                    }
                }
            }
            _ => {}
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
    agent_of(Computer::new())
}

pub fn agent_of(c: Computer) -> Agent {
    Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(c)], Rules::default(), vec![]).expect("the names are free")
}

pub const PLAN: &str = r#"{"plan":["look","do it"]}"#;

pub fn call(tool: &str, args: Value) -> String {
    json!({"tool": tool, "args": args}).to_string()
}

/// What happened in a task driven to its end.
pub struct Run {
    pub asked: Vec<microagent::Approval>,
    pub handed: Vec<microagent::HandOver>,
    /// Every prompt the model was given, in order.
    pub prompts: Vec<String>,
    /// How many times the driver found the window changed just before acting.
    pub changed: u32,
    pub end: Step,
}

impl Run {
    /// Whether the model was told this, at any point.
    pub fn told(&self, words: &str) -> bool {
        self.prompts.iter().any(|p| p.contains(words))
    }

    /// The titles of the asks, in order.
    pub fn titles(&self) -> Vec<String> {
        self.asked.iter().map(|q| q.judged.judgement.title.clone()).collect()
    }
}

/// Drives a task to its end, as a host would: the model's replies come from the script, the
/// person answers each ask with `answer` and says each hand-over was not done, and the driver
/// checks the window just before acting.
pub fn drive(a: &mut Agent, task: &str, s: &mut FakeScreen, model: &mut Model, mut answer: impl FnMut(&microagent::Approval) -> microagent::Answer) -> Run {
    let mut run = Run { asked: vec![], handed: vec![], prompts: vec![], changed: 0, end: Step::Plan(vec![]) };
    let mut step = a.start(task, "");
    for _ in 0..400 {
        step = match step {
            Step::Ask(r) => {
                run.prompts.push(r.prompt.clone());
                a.reply(&model.next())
            }
            Step::Plan(_) => a.approve_plan(true),
            Step::Inspect(i) => a.facts(i.id, s.facts(&i.tool, &i.args)).expect("the step it asked for"),
            Step::Run(c) => {
                let judged = c.judged.clone().expect("an extension's call");
                let now = s.look(&c.name, &c.args).unwrap_or(Value::Null);
                if !microagent_computer::still_same(&judged.inspected, &now) {
                    run.changed += 1;
                    a.changed(c.id).expect("its own call")
                } else {
                    let out = s.run(&c);
                    a.result(c.id, out)
                }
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
                a.handed(h.id, microagent::Ended::NotDone).expect("its own hand-over")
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
