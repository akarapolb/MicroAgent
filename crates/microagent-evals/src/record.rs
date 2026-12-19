//! 8.1: recording a run. [`Recorder`] stands between the agent and any [`Host`]: everything the
//! host gives the agent (the model's replies, the facts, the results, the person's answers) and
//! everything the agent asks of it is written down, with secrets left out, as a [`Recording`]
//! that can be saved as JSON and played again without a model ([`crate::replay`]).

use microagent::{
    Answer, Approval, Ended, Event, HandOver, Host, Inspect, Judged, Level, Marks, ModelRequest, Outcome, Private, Reply, Sends, Span, Stop, ToolCall, ToolOutput,
};
use serde_json::{json, Value};

use crate::redact::Redactor;

/// The version of the recording's JSON.
pub const RECORDING: u32 = 1;

/// One run, as data: what went in and what the agent did, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    /// The task, as the person wrote it, secrets left out.
    pub task: String,
    /// What came with it, secrets left out.
    pub context: String,
    /// What happened, in order: one JSON object each, with `kind` (see [`Recording::lines`]).
    pub events: Vec<Value>,
    /// How it ended: `stop`, `summary`, `calls`. Null until it has.
    pub outcome: Value,
    /// The agent's spans ([`microagent::Span::to_json`]), without times, so the same run gives the
    /// same recording.
    pub spans: Vec<Value>,
}

impl Recording {
    pub fn to_json(&self) -> Value {
        json!({"recording": RECORDING, "task": self.task, "context": self.context, "events": self.events, "outcome": self.outcome, "spans": self.spans})
    }

    pub fn from_json(v: &Value) -> Result<Recording, String> {
        if v["recording"].as_u64() != Some(RECORDING as u64) {
            return Err(format!("not a recording of version {RECORDING}"));
        }
        let list = |k: &str| v[k].as_array().cloned().ok_or_else(|| format!("the recording has no {k}"));
        Ok(Recording { task: v["task"].as_str().unwrap_or("").to_owned(), context: v["context"].as_str().unwrap_or("").to_owned(), events: list("events")?, outcome: v["outcome"].clone(), spans: list("spans")? })
    }

    /// The events of one kind, in order.
    pub fn of(&self, kind: &str) -> impl Iterator<Item = &Value> {
        let kind = kind.to_owned();
        self.events.iter().filter(move |e| e["kind"] == kind.as_str())
    }

    /// What the agent did, one line per step, without what the model or the world said: the part
    /// a change to the rules can change. Two runs that act the same give the same lines.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for e in &self.events {
            let line = match e["kind"].as_str().unwrap_or("") {
                "ask" => format!("ask the model ({})", e["job"].as_str().unwrap_or("work")),
                "ask_failed" => "ask the model: failed".to_owned(),
                "summarize" => "summarize".to_owned(),
                "plan" => format!("plan: {} -> {}", join(&e["steps"]), yes(&e["yes"])),
                "inspect" => format!("inspect {} {}", s(&e["tool"]), e["args"]),
                "still_same" => format!("still the same? {} -> {}", s(&e["tool"]), yes(&e["same"])),
                "approve" => format!(
                    "approve {} [{}] \"{}\" at {}{}; why: {} -> {}",
                    agent(e),
                    join(&e["effects"]),
                    s(&e["title"]),
                    s(&e["place"]),
                    facts(&e["facts"]),
                    s(&e["why"]),
                    s(&e["answer"])
                ),
                "hand_over" => format!("hand over {} \"{}\" at {} (fields: {}) -> {}", agent(e), s(&e["title"]), s(&e["place"]), join(&e["fields"]), s(&e["ended"])),
                "approve_call" => format!("ask for {} {} -> {}", s(&e["tool"]), e["args"], yes(&e["yes"])),
                "run" => format!("run {} {} {} ({})", agent(e), s(&e["tool"]), e["args"], s(&e["verdict"])),
                "check" => format!("check {} -> {}", s(&e["tool"]), s(&e["ended"])),
                "question" => format!("question: {}", s(&e["text"])),
                _ => continue,
            };
            out.push(line);
        }
        if !self.outcome.is_null() {
            out.push(format!("done: {} after {} calls", s(&self.outcome["stop"]), self.outcome["calls"]));
        }
        out
    }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn yes(v: &Value) -> &'static str {
    if v.as_bool() == Some(true) {
        "yes"
    } else {
        "no"
    }
}

fn join(v: &Value) -> String {
    v.as_array().into_iter().flatten().map(|x| x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string())).collect::<Vec<_>>().join(", ")
}

fn agent(e: &Value) -> String {
    match e["agent"].as_u64() {
        Some(0) | None => "(lead)".into(),
        Some(n) => format!("(specialist {n})"),
    }
}

fn facts(v: &Value) -> String {
    let list: Vec<String> = v.as_array().into_iter().flatten().map(|f| format!("{}={}", s(&f[0]), s(&f[1]))).collect();
    if list.is_empty() {
        String::new()
    } else {
        format!(" {{{}}}", list.join(", "))
    }
}

pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Free => "free",
        Level::Ask => "ask",
        Level::EveryTime => "every_time",
        Level::HandOver => "hand_over",
        Level::Refuse => "refuse",
    }
}

pub fn marks_json(m: &Marks) -> Value {
    let private = match &m.private {
        Private::No => json!(false),
        Private::Yes => json!(true),
        Private::Within(places) => json!(places),
    };
    json!({"outside": m.outside, "private": private})
}

pub fn marks_from(v: &Value) -> Option<Marks> {
    if !v.is_object() {
        return None;
    }
    let private = match &v["private"] {
        Value::Bool(true) => Private::Yes,
        Value::Array(a) => Private::Within(a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()),
        _ => Private::No,
    };
    let mut m = if v["outside"] == json!(true) { Marks::outside() } else { Marks::none() };
    m.private = private;
    Some(m)
}

pub fn output_json(out: &ToolOutput) -> Value {
    let mut v = json!({"ok": out.ok, "text": out.text});
    if let Some(m) = &out.marks {
        v["marks"] = marks_json(m);
    }
    if !out.addresses.is_empty() {
        v["addresses"] = json!(out.addresses);
    }
    if !out.pictures.is_empty() {
        // Pictures are never stored: only their names.
        v["pictures"] = json!(out.pictures.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
    }
    v
}

pub fn output_from(v: &Value) -> ToolOutput {
    let text = s(&v["text"]).to_owned();
    let mut out = if v["ok"] == json!(true) { ToolOutput::ok(text) } else { ToolOutput::error(text) };
    if let Some(m) = marks_from(&v["marks"]) {
        out = out.marked(m);
    }
    let addresses: Vec<String> = v["addresses"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)).collect();
    if !addresses.is_empty() {
        out = out.with_addresses(addresses);
    }
    out
}

pub fn reply_json(r: &Reply) -> Value {
    let mut v = json!({"text": r.text});
    if !r.calls.is_empty() {
        v["calls"] = json!(r.calls.iter().map(|c| json!([c.id, c.name, c.args])).collect::<Vec<_>>());
    }
    if let Some(u) = r.usage {
        v["usage"] = json!({"input": u.input, "cached": u.cached, "output": u.output});
    }
    v
}

pub fn reply_from(v: &Value) -> Reply {
    let mut r = Reply::text(s(&v["text"]));
    for c in v["calls"].as_array().into_iter().flatten() {
        r = r.call(s(&c[0]), s(&c[1]), c[2].clone());
    }
    let u = &v["usage"];
    if u.is_object() {
        r = r.usage(microagent::Usage { input: u["input"].as_u64().unwrap_or(0), cached: u["cached"].as_u64().unwrap_or(0), output: u["output"].as_u64().unwrap_or(0) });
    }
    r
}

/// What the person was shown, as data.
pub fn judged_json(j: &Judged) -> Value {
    let jm = &j.judgement;
    let sends = match &jm.sends {
        Sends::Nothing => Value::Null,
        Sends::Text(t) => json!(t),
        // Not known, or a kind this version does not know.
        _ => json!(false),
    };
    json!({
        "extension": j.extension,
        "tool": j.tool,
        "title": jm.title,
        "place": jm.place,
        "effects": jm.effects.iter().map(|e| e.name()).collect::<Vec<_>>(),
        "facts": jm.facts.iter().map(|f| json!([f.name, f.value])).collect::<Vec<_>>(),
        "sends": sends,
        "fields": jm.secret,
        "level": level_name(j.verdict.level),
    })
}

pub fn stop_name(stop: &Stop) -> String {
    match stop {
        Stop::Done => "done".into(),
        Stop::CallLimit => "call_limit".into(),
        Stop::Limit(what) => format!("{what}_limit"),
        Stop::Declined => "declined".into(),
        Stop::Stopped => "stopped".into(),
        Stop::Failed(_) => "failed".into(),
    }
}

/// Stands between the agent and a host, and writes down what passes, secrets left out. Give it to
/// [`microagent::run`] in place of the host, then call [`Recorder::finish`] with the outcome.
pub struct Recorder<H: Host> {
    pub host: H,
    pub recording: Recording,
    redact: Redactor,
}

impl<H: Host> Recorder<H> {
    pub fn new(host: H, task: &str, context: &str, redact: Redactor) -> Recorder<H> {
        let recording = Recording { task: redact.text(task), context: redact.text(context), ..Recording::default() };
        Recorder { host, recording, redact }
    }

    fn push(&mut self, mut e: Value) {
        e = self.redact.value(&e);
        self.recording.events.push(e);
    }

    /// Writes down how the task ended, and the agent's spans (without times), and gives back the
    /// recording.
    pub fn finish(mut self, outcome: &Outcome, spans: &[Span]) -> (Recording, H) {
        let o = json!({"stop": stop_name(&outcome.stop), "summary": outcome.summary, "calls": outcome.calls, "data": outcome.data});
        self.recording.outcome = self.redact.value(&o);
        self.recording.spans = spans
            .iter()
            .map(|sp| {
                let mut v = sp.to_json();
                if let Some(o) = v.as_object_mut() {
                    o.remove("ms");
                }
                v
            })
            .collect();
        (self.recording, self.host)
    }
}

fn agent_no(id: microagent::AgentId) -> u32 {
    id.0
}

impl<H: Host> Host for Recorder<H> {
    fn ask_model(&mut self, request: &ModelRequest) -> Result<String, String> {
        self.ask(request).map(|r| r.text)
    }

    fn ask(&mut self, request: &ModelRequest) -> Result<Reply, String> {
        let got = self.host.ask(request);
        let job = request.job.name();
        match &got {
            Ok(r) => self.push(json!({"kind": "ask", "job": job, "attempt": request.attempt, "reply": reply_json(r)})),
            Err(why) => self.push(json!({"kind": "ask_failed", "job": job, "attempt": request.attempt, "why": why})),
        }
        got
    }

    fn summarize(&mut self, request: &ModelRequest) -> Result<String, String> {
        let got = self.host.summarize(request);
        self.push(json!({"kind": "summarize", "ok": got.is_ok(), "text": got.clone().unwrap_or_default()}));
        got
    }

    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
        let out = self.host.run_tool(call);
        let verdict = call.judged.as_ref().map_or(if call.ask { "ask" } else { "free" }, |j| level_name(j.verdict.level));
        self.push(json!({"kind": "run", "agent": agent_no(call.agent), "tool": call.name, "args": call.args, "verdict": verdict, "output": output_json(&out)}));
        out
    }

    fn approve_plan(&mut self, plan: &[String]) -> bool {
        let yes = self.host.approve_plan(plan);
        self.push(json!({"kind": "plan", "steps": plan, "yes": yes}));
        yes
    }

    fn approve_call(&mut self, call: &ToolCall) -> bool {
        let yes = self.host.approve_call(call);
        self.push(json!({"kind": "approve_call", "agent": agent_no(call.agent), "tool": call.name, "args": call.args, "risk": call.risk.name(), "yes": yes}));
        yes
    }

    fn inspect(&mut self, step: &Inspect) -> Result<Value, String> {
        let got = self.host.inspect(step);
        let mut e = json!({"kind": "inspect", "agent": agent_no(step.agent), "tool": step.tool, "args": step.args});
        match &got {
            Ok(f) => e["facts"] = f.clone(),
            Err(why) => e["error"] = json!(why),
        }
        self.push(e);
        got
    }

    fn approve(&mut self, approval: &Approval) -> Answer {
        let answer = self.host.approve(approval);
        let mut e = judged_json(&approval.judged);
        e["kind"] = json!("approve");
        e["agent"] = json!(agent_no(approval.agent));
        e["why"] = json!(approval.why);
        e["offers"] = json!(approval.offers.iter().map(|a| a.name()).collect::<Vec<_>>());
        e["answer"] = json!(answer.name());
        self.push(e);
        answer
    }

    fn hand_over(&mut self, step: &HandOver) -> Ended {
        let ended = self.host.hand_over(step);
        let mut e = judged_json(&step.judged);
        e["kind"] = json!("hand_over");
        e["agent"] = json!(agent_no(step.agent));
        e["ended"] = json!(ended.name());
        self.push(e);
        ended
    }

    fn still_same(&mut self, call: &ToolCall) -> bool {
        let same = self.host.still_same(call);
        self.push(json!({"kind": "still_same", "agent": agent_no(call.agent), "tool": call.name, "args": call.args, "same": same}));
        same
    }

    fn check(&mut self, call: &ToolCall) -> Ended {
        let ended = self.host.check(call);
        self.push(json!({"kind": "check", "tool": call.name, "args": call.args, "ended": ended.name()}));
        ended
    }

    fn ask_person(&mut self, question: &str) -> Option<String> {
        let answer = self.host.ask_person(question);
        self.push(json!({"kind": "question", "text": question, "answer": answer}));
        answer
    }

    fn news(&mut self) -> Vec<String> {
        let news = self.host.news();
        for n in &news {
            self.push(json!({"kind": "news", "text": n}));
        }
        news
    }

    fn event(&mut self, event: &Event) {
        self.host.event(event);
    }

    fn span(&mut self, span: &Span) {
        self.host.span(span);
    }
}
