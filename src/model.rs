//! The model layer's own types: real messages next to the old text prompt.
//!
//! A host that sets [`crate::Config::messages`] gets [`crate::ModelRequest::messages`] as well as
//! `system` and `prompt`. The messages follow the caching rules: what changes least comes first,
//! the conversation only grows at the end, and old text is cut rarely, in large pieces.

use serde_json::{json, Value};

use crate::agent::Attachment;

/// Who a message is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// The instructions and the tools.
    System,
    /// The person, the app, and results in the text form.
    User,
    /// The model.
    Assistant,
    /// A tool's result in the native form; its message has `call_id`.
    Tool,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

/// One piece of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Block {
    Text(String),
    /// A picture or another file: a task's attachment, or a picture a tool gave back.
    File(Attachment),
    /// A tool call the model made natively, in an assistant message.
    Call(Call),
}

/// One message to the model.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Message {
    pub role: Role,
    pub content: Vec<Block>,
    /// For [`Role::Tool`]: the id of the call this is the result of, as the provider gave it.
    pub call_id: String,
    /// For an assistant message the model sent natively: the provider's own message or blocks,
    /// exactly as they came (with reasoning and signatures some providers need back), and which
    /// provider that was (as in `Reply::from`). Send `raw` back as it is to that provider.
    pub raw: Value,
    pub from: String,
}

impl Message {
    pub fn new(role: Role, text: impl Into<String>) -> Message {
        Message { role, content: vec![Block::Text(text.into())], call_id: String::new(), raw: Value::Null, from: String::new() }
    }

    pub fn with(role: Role, content: Vec<Block>) -> Message {
        Message { role, content, call_id: String::new(), raw: Value::Null, from: String::new() }
    }

    /// The calls in it, in order.
    pub fn calls(&self) -> Vec<&Call> {
        self.content.iter().filter_map(|b| if let Block::Call(c) = b { Some(c) } else { None }).collect()
    }

    /// All its text, in order, without the files.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for b in &self.content {
            if let Block::Text(t) = b {
                s.push_str(t);
            }
        }
        s
    }
}

/// One tool call the model made natively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The provider's own id. Empty when it gave none; the agent then makes one.
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// What a request cost, as the provider reports it. `input` counts every token of the request,
/// `cached` the part of them that came from the provider's cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
    }

    pub fn total(&self) -> u64 {
        self.input + self.output
    }
}

/// The model's reply, as the host got it: give it to [`crate::Agent::reply_with`]. A host that has
/// only text uses [`crate::Agent::reply`], which is the same as `Reply::text`.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Reply {
    /// The words of the reply (without reasoning the provider gave apart).
    pub text: String,
    /// Tool calls the model made natively, in order.
    pub calls: Vec<Call>,
    /// The provider's own assistant message or blocks, kept to be sent back as they came.
    pub raw: Value,
    /// Which provider form `raw` is in: `openai`, `anthropic`, `gemini`, or empty.
    pub from: String,
    /// What the request cost, when the provider said.
    pub usage: Option<Usage>,
    /// How long the request took, in milliseconds, when the host measured it.
    pub ms: Option<u64>,
}

impl Reply {
    pub fn text(text: &str) -> Reply {
        Reply { text: text.to_owned(), ..Reply::default() }
    }

    pub fn usage(mut self, usage: Usage) -> Reply {
        self.usage = Some(usage);
        self
    }

    pub fn ms(mut self, ms: u64) -> Reply {
        self.ms = Some(ms);
        self
    }

    pub fn call(mut self, id: &str, name: &str, args: Value) -> Reply {
        self.calls.push(Call { id: id.to_owned(), name: name.to_owned(), args });
        self
    }

    /// A reply in the OpenAI chat-completions form (also vLLM, llama.cpp, OpenRouter and other
    /// servers that copy it): the whole response, or one choice's `message`.
    pub fn from_openai(v: &Value) -> Result<Reply, String> {
        let m = v.pointer("/choices/0/message").or_else(|| v.get("role").map(|_| v)).ok_or("no choices[0].message in the reply")?;
        let mut r = Reply { text: m["content"].as_str().unwrap_or("").to_owned(), raw: m.clone(), from: "openai".into(), ..Reply::default() };
        for c in m["tool_calls"].as_array().into_iter().flatten() {
            let f = &c["function"];
            r.calls.push(Call { id: c["id"].as_str().unwrap_or("").to_owned(), name: f["name"].as_str().unwrap_or("").to_owned(), args: args_of(&f["arguments"]) });
        }
        let u = &v["usage"];
        if u.is_object() {
            r.usage = Some(Usage {
                input: n(&u["prompt_tokens"]),
                cached: n(&u["prompt_tokens_details"]["cached_tokens"]).max(n(&u["prompt_cache_hit_tokens"])),
                output: n(&u["completion_tokens"]),
            });
        }
        Ok(r)
    }

    /// A reply in the Anthropic messages form: the whole response.
    pub fn from_anthropic(v: &Value) -> Result<Reply, String> {
        let blocks = v["content"].as_array().ok_or("no content in the reply")?;
        let mut r = Reply { raw: v["content"].clone(), from: "anthropic".into(), ..Reply::default() };
        for b in blocks {
            match b["type"].as_str() {
                Some("text") => r.text.push_str(b["text"].as_str().unwrap_or("")),
                Some("tool_use") => r.calls.push(Call { id: b["id"].as_str().unwrap_or("").to_owned(), name: b["name"].as_str().unwrap_or("").to_owned(), args: b["input"].clone() }),
                _ => {}
            }
        }
        let u = &v["usage"];
        if u.is_object() {
            let cached = n(&u["cache_read_input_tokens"]);
            r.usage = Some(Usage { input: n(&u["input_tokens"]) + cached + n(&u["cache_creation_input_tokens"]), cached, output: n(&u["output_tokens"]) });
        }
        Ok(r)
    }

    /// A reply in the Gemini `generateContent` form: the whole response.
    pub fn from_gemini(v: &Value) -> Result<Reply, String> {
        let content = v.pointer("/candidates/0/content").ok_or("no candidates[0].content in the reply")?;
        let mut r = Reply { raw: content.clone(), from: "gemini".into(), ..Reply::default() };
        for p in content["parts"].as_array().into_iter().flatten() {
            if let Some(f) = p.get("functionCall") {
                r.calls.push(Call { id: f["id"].as_str().unwrap_or("").to_owned(), name: f["name"].as_str().unwrap_or("").to_owned(), args: f["args"].clone() });
            } else if p["thought"] != json!(true) {
                r.text.push_str(p["text"].as_str().unwrap_or(""));
            }
        }
        let u = &v["usageMetadata"];
        if u.is_object() {
            r.usage = Some(Usage { input: n(&u["promptTokenCount"]), cached: n(&u["cachedContentTokenCount"]), output: n(&u["candidatesTokenCount"]) + n(&u["thoughtsTokenCount"]) });
        }
        Ok(r)
    }
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

/// OpenAI gives arguments as JSON text. Text that is not JSON is kept as text, and the tool's
/// check then says what is wrong.
fn args_of(v: &Value) -> Value {
    match v {
        Value::String(s) if s.trim().is_empty() => json!({}),
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
        Value::Null => json!({}),
        other => other.clone(),
    }
}

/// What a request is for. A host may send some jobs to a cheaper model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Job {
    /// Before the plan is approved: looking, asking, making the plan.
    Plan,
    /// Carrying out the task.
    #[default]
    Work,
    /// Summarising older steps ([`crate::Step::Summarize`]).
    Summary,
    /// A specialist's work, handed over by the lead.
    Helper,
}

impl Job {
    pub fn name(self) -> &'static str {
        match self {
            Job::Plan => "plan",
            Job::Work => "work",
            Job::Summary => "summary",
            Job::Helper => "helper",
        }
    }
}

/// One request to the model or one tool call, as data, for the host to keep or send where it wants
/// ([`crate::Agent::spans`]). Only names, numbers and fixed words: never arguments, results, or
/// the words of the model, the person or the provider, so no secret can be in it.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Span {
    /// `model` or `tool`.
    pub kind: &'static str,
    /// It was a specialist's.
    pub helper: bool,
    /// For a request: what it was for, and which try.
    pub job: Option<Job>,
    pub attempt: u32,
    /// For a call: the tool's name.
    pub tool: String,
    /// How long it took, when the host said ([`Reply::ms`], [`crate::ToolOutput::took`]).
    pub ms: Option<u64>,
    /// For a request: tokens in (with those from the cache) and out, when the provider said.
    pub usage: Option<Usage>,
    /// For a call: `free`, `ask`, `every_time`, `hand_over` or `refuse`.
    pub verdict: &'static str,
    /// For a request: `plan`, `call`, `calls`, `final`, `unusable`, `too_long` or `failed`. For a
    /// call: `ok`, `error`, `declined`, `not_done` or `ended`.
    pub result: &'static str,
}

impl Span {
    pub fn to_json(&self) -> Value {
        let mut v = json!({"kind": self.kind, "result": self.result});
        if self.helper {
            v["helper"] = json!(true);
        }
        if let Some(j) = self.job {
            v["job"] = json!(j.name());
            v["attempt"] = json!(self.attempt);
        }
        if !self.tool.is_empty() {
            v["tool"] = json!(self.tool);
            v["verdict"] = json!(self.verdict);
        }
        if let Some(ms) = self.ms {
            v["ms"] = json!(ms);
        }
        if let Some(u) = self.usage {
            v["tokens"] = json!({"input": u.input, "cached": u.cached, "output": u.output});
        }
        v
    }
}
