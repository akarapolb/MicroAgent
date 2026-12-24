//! A scenario driven only through JSON, as a host in another language would: `step_json` turns
//! each step into a message, and `apply_json` takes the host's answer. The runner plays the host's
//! side for the steps that need no person (the scripted model, the driver's facts, carrying out a
//! call, a check after a restart) and stops at each step that does: the install, the plan, an
//! approval, a hand-over, or a host tool that needs a yes. The command line's scenario 8 and the
//! web page both use it, so they show the same messages.

use std::time::Duration;

use microagent::{error_json, Agent, Answer, Config, FinalStream, ToolCall, ToolOutput};
use serde_json::{json, Value};

use crate::brain::{Brain, Pending};
use crate::drive::{ask_person, line, Asked, Played};
use crate::person::{Card, Person};
use crate::setup::Setup;

pub struct Runner<'a> {
    setup: Setup,
    config: Config,
    brain: Brain<'a>,
    agent: Option<Agent>,
    pub played: Played,
    /// What happened since the last view: `{"dir":"in"|"out","msg":..}` or `{"dir":"note","text":..}`.
    log: Vec<Value>,
    /// The message the person must answer, if any.
    waiting: Option<Value>,
    restarted: bool,
    result: Option<String>,
    /// What the person asked: the scenario's task, or their own first message in a chat.
    task: String,
    /// The task has begun (an install the person refused never begins one).
    begun: bool,
    /// Step by step: the runner stops before each model call and each call it would carry out
    /// itself, so the person can stop the agent between them. A chat on the page runs so.
    pace: bool,
    /// What the runner does next, when it stopped for the pace and not for the person.
    working: Option<Value>,
    /// Model calls stream: `go` sends one and returns, and each `go` after it shows what has come.
    stream: bool,
    /// The model call under way, with its `ask` message, when the runner streams.
    calling: Option<(Value, Pending)>,
}

impl<'a> Runner<'a> {
    pub fn new(setup: Setup, config: Config, brain: Brain<'a>) -> Runner<'a> {
        let task = setup.task.to_owned();
        Runner { setup, config, brain, agent: None, played: Played::default(), log: Vec::new(), waiting: None, restarted: false, result: None, task, begun: false, pace: false, working: None, stream: false, calling: None }
    }

    /// The person's own task in place of the scenario's: the first message of a chat.
    pub fn with_task(mut self, task: &str) -> Runner<'a> {
        task.clone_into(&mut self.task);
        self
    }

    /// Step by step: each [`Runner::go`] makes at most one model call or carries out one call.
    /// Model calls stream (with the pace): each `go` while the model writes waits a moment and
    /// shows what has come so far, so the page can show it, and Stop can end the call.
    pub fn with_stream(mut self) -> Runner<'a> {
        self.stream = true;
        self
    }

    pub fn with_pace(mut self) -> Runner<'a> {
        self.pace = true;
        self
    }

    fn note(&mut self, text: String) {
        self.log.push(json!({"dir": "note", "text": text}));
    }

    /// Starts: the install review first if the scenario has one, else the task.
    pub fn start(&mut self) -> Value {
        match self.setup.install.clone() {
            Some(i) => self.waiting = Some(json!({"step": "install", "lines": i.lines, "warnings": i.warnings})),
            None => self.begin(),
        }
        self.view()
    }

    fn begin(&mut self) {
        self.agent = Some(self.setup.agent(self.config.clone()));
        self.begun = true;
        let begin = json!({"do": "begin", "task": self.task, "context": ""});
        self.send(begin).expect("begin is a right answer");
    }

    /// The person's answer to the waiting message, as JSON text: an `apply_json` answer
    /// (`approve_plan`, `decide`, `handed`), `{"do":"install","yes":..}` for the install, or
    /// `decide` for a host tool that needs a yes. A wrong answer changes nothing and comes back as
    /// `error` in the view.
    pub fn answer(&mut self, text: &str) -> Value {
        let Some(waiting) = self.waiting.clone() else { return self.view_with_error("nothing is waiting for an answer") };
        let Ok(a) = serde_json::from_str::<Value>(text) else { return self.view_with_error("the answer is not JSON") };
        match waiting["step"].as_str().unwrap_or("") {
            "install" => {
                self.waiting = None;
                self.log.push(json!({"dir": "in", "msg": a}));
                if a["yes"].as_bool() == Some(true) {
                    self.begin();
                } else {
                    self.note("not installed: nothing from the plugin reaches the model".into());
                    self.played.ended_early = Some("not installed".into());
                    self.finish();
                }
            }
            // A host tool the policy says needs a yes: the run waits on the person.
            "run" => {
                let yes = matches!(a["answer"].as_str(), Some("once"));
                self.played.asked.push(Asked { tool: waiting["tool"].as_str().unwrap_or("").into(), title: waiting["summary"].as_str().unwrap_or("").into(), level: None, offers: vec![Answer::Once, Answer::No], answer: if yes { Answer::Once } else { Answer::No } });
                self.waiting = None;
                let out = if yes { self.carry_out(&waiting) } else { ToolOutput::declined() };
                let _ = self.send(json!({"do": "result", "id": waiting["id"], "ok": out.ok, "text": out.text, "addresses": out.addresses}));
            }
            step => {
                // Recorded first: the task may run to its end inside this answer.
                let (asked, handed) = (self.played.asked.len(), self.played.handed.len());
                match step {
                    "approve" => {
                        let offers = offers_of(&waiting);
                        let answer = a["answer"].as_str().and_then(Answer::from_name).unwrap_or(Answer::No);
                        self.played.asked.push(Asked { tool: waiting["tool"].as_str().unwrap_or("").into(), title: waiting["title"].as_str().unwrap_or("").into(), level: None, offers, answer });
                    }
                    "hand_over" => {
                        self.played.handed.push(waiting["title"].as_str().unwrap_or("").into());
                        self.setup.world.handed(&waiting, a["ended"] == "done");
                    }
                    _ => {}
                }
                self.waiting = None;
                if let Err(e) = self.send(a.clone()) {
                    self.played.asked.truncate(asked);
                    self.played.handed.truncate(handed);
                    self.waiting = Some(waiting);
                    return self.view_with_error(&error_json(&e));
                }
            }
        }
        self.view()
    }

    /// The person says something more after the agent finished: the next message of a chat
    /// (`{"do":"say"}`, with `Config::chat`). The same agent and the same world go on; what this
    /// message's result line says is about this message only. Refused while a step waits on the
    /// person or the agent is still at work.
    pub fn say(&mut self, text: &str) -> Value {
        if !self.begun && self.result.is_some() {
            return self.view_with_error("the plugin was not installed, so this chat cannot go on: start a new chat");
        }
        if !self.begun || self.result.is_none() || self.waiting.is_some() || self.working.is_some() || self.calling.is_some() {
            return self.view_with_error("the agent is not finished with the last message");
        }
        if !self.config.chat {
            return self.view_with_error("this agent is not set up for a conversation");
        }
        let (result, played) = (self.result.take(), std::mem::take(&mut self.played));
        if let Err(e) = self.send(json!({"do": "say", "text": text, "context": ""})) {
            // Nothing changed: the last message stays finished.
            (self.result, self.played) = (result, played);
            return self.view_with_error(&error_json(&e));
        }
        self.view()
    }

    /// The next step, when the runner stopped for the pace: a model call, or a call carried out.
    /// When model calls stream, the first `go` sends the call, and each `go` waits up to 0.4 s and
    /// shows what has come, until the reply is in and goes to the agent.
    pub fn go(&mut self) -> Value {
        if self.calling.is_none() {
            let Some(msg) = self.working.take() else { return self.view_with_error("the agent is not at work") };
            if !(self.stream && msg["step"] == "ask") {
                if let Some(answer) = self.host_answer(&msg) {
                    self.answer_agent(answer);
                }
                return self.view();
            }
            let pending = self.brain.start(msg["system"].as_str().unwrap_or(""), msg["prompt"].as_str().unwrap_or(""), msg["max_tokens"].as_u64().unwrap_or(800) as u32, true);
            self.calling = Some((msg, pending));
        }
        if !self.calling.as_ref().is_some_and(|(_, p)| p.wait(Duration::from_millis(400))) {
            return self.view();
        }
        let (_, pending) = self.calling.take().expect("a call");
        let answer = model_answer(self.brain.finish(pending));
        self.answer_agent(answer);
        self.view()
    }

    fn answer_agent(&mut self, answer: Value) {
        if let Err(e) = self.send(answer) {
            self.note(format!("error: {}", error_json(&e)));
            self.finish();
        }
    }

    /// The person presses Stop: the message ends now (`{"do":"stop"}`), and the permissions for
    /// it with it. A call that waited, for a yes or for its turn, is told it was not run, so the
    /// agent and the next message know it never happened; a call handed to the person stays
    /// "may have happened". The conversation goes on with the next message.
    pub fn stop(&mut self) -> Value {
        if !self.begun || self.result.is_some() {
            return self.view_with_error("the agent is not at work");
        }
        // A model call still streaming ends now; the most it could have cost is counted.
        if let Some((_, pending)) = self.calling.take() {
            self.brain.cancel(pending);
        }
        let waited = self.working.take().or_else(|| self.waiting.take());
        if let Some(m) = waited.filter(|m| m["step"] == "run") {
            let not_run = json!({"do": "result", "id": m["id"], "ok": false, "text": "not run: the person pressed Stop"});
            let agent = self.agent.as_mut().expect("a task");
            if let Ok(step) = agent.apply_json(&not_run.to_string()) {
                let out: Value = serde_json::from_str(&agent.step_json(&step)).expect("JSON");
                self.log.push(json!({"dir": "in", "msg": not_run}));
                self.log.push(json!({"dir": "out", "msg": out}));
            }
        }
        let _ = self.send(json!({"do": "stop"}));
        if self.result.is_none() {
            self.finish();
        }
        self.view()
    }

    /// Takes back a permission, in the JSON `grants_json` gives. Not a step: the open one stays.
    pub fn revoke(&mut self, permission: &str) -> Value {
        let Some(agent) = self.agent.as_mut() else { return self.view_with_error("no task yet") };
        match agent.revoke_json(permission) {
            Ok(()) => {
                let now = agent.grants_json();
                self.note(format!("revoke_json({permission}) -> grants_json is now {now}"));
                self.view()
            }
            Err(e) => self.view_with_error(&error_json(&e)),
        }
    }

    /// What the page or the command line shows: the new log entries, what waits for the person,
    /// the permissions held, and the result once the task is over.
    pub fn view(&mut self) -> Value {
        let grants: Value = self.agent.as_ref().map_or(json!([]), |a| serde_json::from_str(&a.grants_json()).unwrap_or(json!([])));
        // At work: what comes next, a model call or a call carried out (`go` does it).
        let mut working = self.working.as_ref().map(|m| if m["step"] == "ask" { json!({"next": "model"}) } else { json!({"next": "tool", "tool": m["tool"], "args": m["args"]}) });
        // A model call streaming: what it wrote so far, and the answer in it, when it is a final one.
        if let Some((_, p)) = &self.calling {
            let so_far = p.so_far();
            let answer = FinalStream::default().feed(&so_far);
            working = Some(json!({"next": "model", "so_far": so_far, "answer": answer}));
        }
        json!({"log": std::mem::take(&mut self.log), "waiting": self.waiting, "working": working, "grants": grants, "done": self.result.is_some(), "result": self.result})
    }

    fn view_with_error(&mut self, e: &str) -> Value {
        let mut v = self.view();
        v["error"] = json!(e);
        v
    }

    fn finish(&mut self) {
        let agent = self.agent.take().unwrap_or_else(|| self.setup.agent(self.config.clone()));
        self.result = Some((self.setup.result)(self.setup.world.as_ref(), &self.played, &agent));
        self.agent = Some(agent);
    }

    /// The call a `run` message names, carried out by the world.
    fn carry_out(&mut self, msg: &Value) -> ToolOutput {
        let mut call = ToolCall::new(msg["tool"].as_str().unwrap_or(""), msg["args"].clone());
        call.id = msg["id"].as_u64().unwrap_or(0) as u32;
        self.played.ran.push(call.name.clone());
        self.setup.world.run(&call)
    }

    /// Gives the agent one answer, then plays the host's side until a step needs the person.
    fn send(&mut self, first: Value) -> Result<(), microagent::AgentError> {
        let mut answer = first;
        let mut checked_first = false;
        for _ in 0..400 {
            let agent = self.agent.as_mut().expect("a task");
            let step = agent.apply_json(&answer.to_string());
            let step = match step {
                Ok(s) => s,
                // The person's own answer was wrong: nothing changed, tell them.
                Err(e) if !checked_first => return Err(e),
                Err(e) => {
                    self.note(format!("error: {}", error_json(&e)));
                    self.finish();
                    return Ok(());
                }
            };
            checked_first = true;
            self.log.push(json!({"dir": "in", "msg": answer}));
            let mut msg: Value = serde_json::from_str(&agent.step_json(&step)).expect("JSON");
            self.log.push(json!({"dir": "out", "msg": msg}));

            // A restart, where the scenario has one: save, carry the call out, lose power, open.
            if msg["step"] == "run" && !self.restarted && self.setup.restart_at == msg["tool"].as_str() {
                self.restarted = true;
                let snapshot = agent.snapshot();
                let revision = agent.revision();
                self.note(format!("save: snapshot taken at revision {revision} ({} bytes of JSON), with {} in the host's hands", snapshot.len(), msg["tool"].as_str().unwrap_or("")));
                let out = self.carry_out(&msg);
                self.note(format!("the host carried it out ({}), then the program stopped before it reported the result", crate::drive::cut(&out.text, 50)));
                let mut agent = self.setup.reopen(self.config.clone(), &snapshot).expect("the snapshot opens");
                self.note("Agent::open, then resume()".into());
                let step = agent.resume();
                msg = serde_json::from_str(&agent.step_json(&step)).expect("JSON");
                self.log.push(json!({"dir": "out", "msg": msg}));
                self.agent = Some(agent);
            }

            // Step by step: a model call, or a call the runner carries out itself, waits for `go`.
            let auto_run = msg["step"] == "run" && !(msg["judged"].is_null() && msg["ask"].as_bool() != Some(false));
            if self.pace && (msg["step"] == "ask" || auto_run) {
                self.working = Some(msg);
                return Ok(());
            }
            match self.host_answer(&msg) {
                Some(a) => answer = a,
                None => return Ok(()),
            }
        }
        self.note("the agent did not stop".into());
        self.finish();
        Ok(())
    }

    /// The host's answer to a step that needs no person, or `None` when the runner stops: a step
    /// that waits on the person, or the end.
    fn host_answer(&mut self, msg: &Value) -> Option<Value> {
        let id = msg["id"].clone();
        Some(match msg["step"].as_str().unwrap_or("") {
            "ask" => model_answer(self.brain.answer(msg["system"].as_str().unwrap_or(""), msg["prompt"].as_str().unwrap_or(""), msg["max_tokens"].as_u64().unwrap_or(800) as u32)),
            "inspect" => match self.setup.world.inspect(msg["tool"].as_str().unwrap_or(""), &msg["args"]) {
                Ok(facts) => json!({"do": "facts", "id": id, "facts": facts}),
                Err(e) => json!({"do": "facts", "id": id, "error": e}),
            },
            // A host tool the policy says needs a yes (`ask`, and not judged by an extension).
            "run" if msg["judged"].is_null() && msg["ask"].as_bool() != Some(false) => {
                let mut w = msg.clone();
                w["offers"] = json!(["once", "no"]);
                self.waiting = Some(w);
                return None;
            }
            "run" => {
                let out = self.carry_out(msg);
                json!({"do": "result", "id": id, "ok": out.ok, "text": out.text, "addresses": out.addresses})
            }
            // After a restart: it may have happened. Never run again; here nobody knows.
            "check" => {
                self.played.checked.push(msg["tool"].as_str().unwrap_or("").into());
                json!({"do": "settle", "id": id, "ended": "unknown"})
            }
            "plan" | "approve" | "hand_over" => {
                self.waiting = Some(msg.clone());
                return None;
            }
            "done" => {
                self.played.summary = msg["summary"].as_str().unwrap_or("").into();
                self.finish();
                return None;
            }
            // A step this host does not know: the careful answer, never a yes.
            _ => json!({"do": "unsupported"}),
        })
    }
}

/// The agent's answer to its model call: the reply, or why there is none.
fn model_answer(reply: Result<microagent::Reply, String>) -> Value {
    match reply {
        Ok(r) => {
            let mut a = json!({"do": "reply", "text": r.text});
            if let Some(u) = r.usage {
                a["usage"] = json!({"input": u.input, "cached": u.cached, "output": u.output});
            }
            a
        }
        Err(why) => json!({"do": "fail", "why": why}),
    }
}

fn offers_of(msg: &Value) -> Vec<Answer> {
    // An answer name this host does not know is left out: it is never chosen.
    msg["offers"].as_array().into_iter().flatten().filter_map(Value::as_str).filter_map(Answer::from_name).collect()
}

/// The card a person sees for an `approve` message, or for a host tool that needs a yes.
pub fn card_of(msg: &Value) -> Card {
    let host_tool = msg["step"] == "run";
    Card {
        title: msg[if host_tool { "summary" } else { "title" }].as_str().unwrap_or("").into(),
        place: if host_tool { "this app".into() } else { msg["place"].as_str().unwrap_or("").into() },
        why: if host_tool { "your policy asks before this kind of tool runs".into() } else { msg["why"].as_str().unwrap_or("").into() },
        effects: msg["effects"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        facts: msg["facts"].as_array().into_iter().flatten().map(|f| (f["name"].as_str().unwrap_or("").to_owned(), f["value"].as_str().unwrap_or("").to_owned())).collect(),
        offers: offers_of(msg),
    }
}

/// The person's answer to a waiting message, from the keyboard (or `--auto`).
pub fn person_answers(person: &mut Person, msg: &Value) -> Value {
    let id = msg["id"].clone();
    match msg["step"].as_str().unwrap_or("") {
        "install" => {
            for l in msg["lines"].as_array().into_iter().flatten() {
                line("review", l.as_str().unwrap_or(""));
            }
            for w in msg["warnings"].as_array().into_iter().flatten() {
                line("warning", w.as_str().unwrap_or(""));
            }
            json!({"do": "install", "yes": person.agree("            install it? [y]es / [n]o: ")})
        }
        "plan" => {
            let (yes, permissions) = person.plan(msg["permissions"].is_array());
            json!({"do": "approve_plan", "yes": yes, "permissions": permissions})
        }
        "approve" | "run" => json!({"do": "decide", "id": id, "answer": ask_person(person, &card_of(msg)).name()}),
        "hand_over" => json!({"do": "handed", "id": id, "ended": person.hand_over().name()}),
        _ => json!({"do": "unsupported"}),
    }
}

/// A message as shown on a terminal: the model's long texts become their length.
pub fn shown(msg: &Value) -> String {
    let mut m = msg.clone();
    for k in ["system", "prompt"] {
        if let Some(s) = m[k].as_str() {
            m[k] = json!(format!("<{} chars>", s.len()));
        }
    }
    m.to_string()
}
