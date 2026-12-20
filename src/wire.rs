//! The JSON form of every step and every answer, for hosts in other languages. One message per
//! step, one per answer; a host writes no format of its own.

use serde_json::{json, Value};

use crate::agent::{Agent, Attachment, Step, Stop};
use crate::model::{Block, Job, Message, Reply, Usage};
use crate::gate::{self, Answer, Ended};
use crate::tool::{ToolCall, ToolOutput};
use crate::types::{AgentError, AgentId, Input};

/// The number of this JSON form. New fields may be added to it; changing or removing one makes a
/// new number.
pub const WIRE: u32 = 1;

fn file_json(f: &Attachment) -> Value {
    json!({"name": f.name, "mime": f.mime, "data": f.data})
}

fn file_from(v: &Value) -> Attachment {
    Attachment { name: v["name"].as_str().unwrap_or("").into(), mime: v["mime"].as_str().unwrap_or("").into(), data: v["data"].as_str().unwrap_or("").into() }
}

fn message_json(m: &Message) -> Value {
    let content: Vec<Value> = m
        .content
        .iter()
        .map(|b| match b {
            Block::Text(t) => json!({"type": "text", "text": t}),
            Block::File(f) => json!({"type": "file", "name": f.name, "mime": f.mime, "data": f.data}),
            Block::Call(c) => json!({"type": "call", "id": c.id, "name": c.name, "args": c.args}),
        })
        .collect();
    let mut v = json!({"role": m.role.name(), "content": content});
    if !m.call_id.is_empty() {
        v["call_id"] = json!(m.call_id);
    }
    if !m.raw.is_null() {
        v["raw"] = m.raw.clone();
        v["from"] = json!(m.from);
    }
    v
}

/// A reply in JSON: `text`, and optionally `calls` ([{id, name, args}]), `raw`, `from`, `usage`
/// ({input, cached, output}) and `ms`.
fn reply_from(v: &Value) -> Reply {
    let mut r = Reply::text(v["text"].as_str().unwrap_or(""));
    for c in v["calls"].as_array().into_iter().flatten() {
        r = r.call(c["id"].as_str().unwrap_or(""), c["name"].as_str().unwrap_or(""), c["args"].clone());
    }
    r.raw = v["raw"].clone();
    r.from = v["from"].as_str().unwrap_or("").to_owned();
    if v["usage"].is_object() {
        let u = &v["usage"];
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        r.usage = Some(Usage { input: n("input"), cached: n("cached"), output: n("output") });
    }
    r.ms = v["ms"].as_u64();
    r
}

fn call_fields(m: &mut Value, c: &ToolCall) {
    m["id"] = json!(c.id);
    m["call"] = json!(c.call);
    m["agent"] = json!(c.agent.0);
    m["tool"] = json!(c.name);
    m["args"] = c.args.clone();
    m["summary"] = json!(c.summary);
    m["risk"] = json!(c.risk.name());
    m["ask"] = json!(c.ask);
    m["judged"] = c.judged.as_ref().map(gate::judged_json).unwrap_or(Value::Null);
}

/// An error as a message: `code` and `text`. The step before it is still open.
pub fn error_json(e: &AgentError) -> String {
    let code = match e {
        AgentError::WrongStep => "wrong_step",
        AgentError::WrongCall => "wrong_call",
        AgentError::NotOffered(_) => "not_offered",
        AgentError::DuplicateTool(_) => "duplicate_tool",
        AgentError::DuplicateExtension(_) => "duplicate_extension",
        AgentError::MissingExtension(_) => "missing_extension",
        AgentError::OldSnapshot => "old_snapshot",
        AgentError::BadSnapshot(_) => "bad_snapshot",
        AgentError::Extension { .. } => "extension",
        AgentError::BadAnswer(_) => "bad_answer",
    };
    json!({"wire": WIRE, "step": "error", "code": code, "text": e.to_string()}).to_string()
}

impl Agent {
    /// A step as one JSON message, with `wire`, `revision` and `step`.
    pub fn step_json(&self, step: &Step) -> String {
        let mut m = json!({"wire": WIRE, "revision": self.revision()});
        let kind = match step {
            Step::Ask(r) | Step::Summarize(r) => {
                m["system"] = json!(r.system);
                m["prompt"] = json!(r.prompt);
                m["max_tokens"] = json!(r.max_tokens);
                m["attachments"] = json!(r.attachments.iter().map(file_json).collect::<Vec<_>>());
                m["pictures"] = json!(r.pictures.iter().map(|p| json!({"at": p.at, "picture": file_json(&p.picture)})).collect::<Vec<_>>());
                // Only for a host that asked for messages or native calls, so older hosts see the same.
                if !r.messages.is_empty() {
                    m["messages"] = json!(r.messages.iter().map(message_json).collect::<Vec<_>>());
                    m["stable"] = json!(r.stable);
                }
                if !r.tools.is_empty() {
                    m["tools"] = json!(r.tools);
                }
                // Absent means work, and a first try.
                if r.job != Job::Work {
                    m["job"] = json!(r.job.name());
                }
                if r.attempt > 0 {
                    m["attempt"] = json!(r.attempt);
                }
                if matches!(step, Step::Ask(_)) {
                    "ask"
                } else {
                    "summarize"
                }
            }
            Step::Plan(steps) => {
                m["steps"] = json!(steps);
                if !self.plan_permissions().is_empty() {
                    m["permissions"] = json!(self.plan_permissions().iter().map(crate::gate::grant_json).collect::<Vec<_>>());
                }
                "plan"
            }
            Step::Question(q) => {
                m["text"] = json!(q);
                "question"
            }
            Step::Run(c) => {
                call_fields(&mut m, c);
                "run"
            }
            Step::Check(c) => {
                call_fields(&mut m, c);
                "check"
            }
            Step::Inspect(s) => {
                m["id"] = json!(s.id);
                m["call"] = json!(s.call);
                m["agent"] = json!(s.agent.0);
                m["tool"] = json!(s.tool);
                m["args"] = s.args.clone();
                "inspect"
            }
            Step::Approve(a) => {
                let j = &a.judged.judgement;
                m["id"] = json!(a.id);
                m["call"] = json!(a.call);
                m["agent"] = json!(a.agent.0);
                m["extension"] = json!(a.judged.extension);
                m["tool"] = json!(a.judged.tool);
                m["title"] = json!(j.title);
                m["place"] = json!(j.place);
                m["effects"] = gate::effects_json(&j.effects);
                m["facts"] = json!(j.facts.iter().map(|f| json!({"name": f.name, "value": f.value})).collect::<Vec<_>>());
                m["sends"] = gate::sends_json(&j.sends);
                m["why"] = json!(a.why);
                m["offers"] = json!(a.offers.iter().map(|o| o.name()).collect::<Vec<_>>());
                "approve"
            }
            Step::HandOver(h) => {
                m["id"] = json!(h.id);
                m["call"] = json!(h.call);
                m["agent"] = json!(h.agent.0);
                m["title"] = json!(h.judged.judgement.title);
                m["place"] = json!(h.judged.judgement.place);
                m["fields"] = json!(h.judged.judgement.secret);
                "hand_over"
            }
            Step::Done(o) => {
                m["stop"] = json!(o.stop.label());
                m["failed"] = json!(matches!(o.stop, Stop::Failed(_)));
                m["summary"] = json!(o.summary);
                m["calls"] = json!(o.calls);
                m["data"] = o.data.clone();
                m["unsettled"] = match &o.unsettled {
                    Some(c) => {
                        let mut u = json!({});
                        call_fields(&mut u, c);
                        u
                    }
                    None => Value::Null,
                };
                "done"
            }
        };
        m["step"] = json!(kind);
        m.to_string()
    }

    /// Every step that is ready ([`Agent::ready`]), as a JSON list of step messages, each with
    /// `agent` and `name`.
    pub fn ready_json(&mut self) -> String {
        let list: Vec<Value> = self
            .ready()
            .iter()
            .map(|r| {
                let mut m: Value = serde_json::from_str(&self.step_json(&r.step)).unwrap_or(Value::Null);
                m["agent"] = json!(r.agent.0);
                m["name"] = json!(r.name);
                m
            })
            .collect();
        Value::Array(list).to_string()
    }

    /// The permissions held now ([`Agent::grants`]), as a JSON list of `{extension, place,
    /// effects, always}`, with `tool` when one covers a single tool: to store, show and take back.
    pub fn grants_json(&self) -> String {
        Value::Array(self.grants().iter().map(gate::grant_json).collect()).to_string()
    }

    /// Takes back one permission ([`Agent::revoke`]), given as [`Agent::grants_json`] lists it.
    /// Not a step: the open step stays. A permission the agent does not hold changes nothing.
    /// Taking back can only make the agent ask more, never less.
    pub fn revoke_json(&mut self, permission: &str) -> Result<(), AgentError> {
        let v: Value = serde_json::from_str(permission).map_err(|_| AgentError::BadAnswer("not JSON".into()))?;
        if !v["extension"].is_string() || !v["place"].is_string() {
            return Err(AgentError::BadAnswer("extension and place are needed".into()));
        }
        self.revoke(&gate::grant_from(&v));
        Ok(())
    }

    /// An answer as one JSON message, with `do`, and `id` where the step had one. An answer it
    /// does not know, or one with a field missing, is refused, and nothing changes.
    pub fn apply_json(&mut self, answer: &str) -> Result<Step, AgentError> {
        let v: Value = serde_json::from_str(answer).map_err(|_| AgentError::BadAnswer("not JSON".into()))?;
        // With agents side by side, an answer without a number names its agent.
        if let (Some(agent), true) = (v["agent"].as_u64(), v["id"].is_null()) {
            if !matches!(v["do"].as_str(), Some("begin" | "say" | "stop" | "steer")) {
                let agent = u32::try_from(agent).map_err(|_| AgentError::BadAnswer("agent is too large".into()))?;
                self.focus(AgentId(agent))?;
            }
        }
        let text = |k: &str| -> Result<String, AgentError> { v[k].as_str().map(str::to_owned).ok_or_else(|| AgentError::BadAnswer(format!("{k} is missing"))) };
        let opt = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        let id = || -> Result<u32, AgentError> { v["id"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| AgentError::BadAnswer("id is missing or too large".into())) };
        let ended = || -> Result<Ended, AgentError> { v["ended"].as_str().and_then(Ended::from_name).ok_or_else(|| AgentError::BadAnswer("ended must be done, not_done or unknown".into())) };
        let marks = |k: &str| v[k].is_object().then(|| gate::marks_from(&v[k]));
        match v["do"].as_str().unwrap_or("") {
            "begin" => {
                let mut input = Input::new(&text("task")?);
                input.context = opt("context");
                input.context_marks = marks("marks");
                input.attachments = v["attachments"].as_array().into_iter().flatten().map(|f| (file_from(f), f["marks"].is_object().then(|| gate::marks_from(&f["marks"])))).collect();
                Ok(self.begin(input))
            }
            "say" => Ok(self.say_marked(&text("text")?, &opt("context"), marks("marks"))),
            "reply" if v["calls"].is_array() || v["usage"].is_object() || v["ms"].is_u64() => Ok(self.reply_with(reply_from(&v))),
            "reply" => Ok(self.reply(&text("text")?)),
            "summary" => Ok(self.summary(&text("text")?)),
            "fail" => Ok(self.fail(&opt("why"))),
            "model_failed" => Ok(self.model_failed(&opt("why"))),
            "summary_failed" => Ok(self.summary_failed()),
            "approve_plan" => Ok(self.approve_plan_with(v["yes"].as_bool().ok_or_else(|| AgentError::BadAnswer("yes is missing".into()))?, v["permissions"].as_bool().unwrap_or(false))),
            "answer" => Ok(self.answer(&text("text")?)),
            "facts" => {
                let facts = match (v.get("error").and_then(Value::as_str), v.get("facts")) {
                    (Some(e), _) => Err(e.to_owned()),
                    (None, Some(f)) => Ok(f.clone()),
                    (None, None) => return Err(AgentError::BadAnswer("facts or error is missing".into())),
                };
                self.facts(id()?, facts)
            }
            "decide" => {
                let a = v["answer"].as_str().and_then(Answer::from_name).ok_or_else(|| AgentError::BadAnswer("answer must be once, task, always or no".into()))?;
                self.decide(id()?, a)
            }
            "handed" => self.handed(id()?, ended()?),
            "settle" => self.settle(id()?, ended()?),
            "changed" => self.changed(id()?),
            "result" => {
                let words = opt("text");
                let mut out = if v["ok"].as_bool().unwrap_or(true) { ToolOutput::ok(words) } else { ToolOutput::error(words) };
                out = out.with_pictures(v["pictures"].as_array().into_iter().flatten().map(file_from).collect());
                out.marks = marks("marks");
                out.addresses = v["addresses"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_owned)).collect();
                Ok(self.result(id()?, out))
            }
            "stop" => Ok(self.stop()),
            // Not a step: the person's words wait for the next request, and the open step stays.
            "steer" => {
                if !self.steer(&text("text")?) {
                    return Err(AgentError::WrongStep);
                }
                Ok(self.resume())
            }
            "unsupported" => Ok(self.unsupported()),
            other => Err(AgentError::BadAnswer(format!("unknown answer {other:?}"))),
        }
    }
}
