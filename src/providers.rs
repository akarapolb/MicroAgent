//! A request in the shapes two common providers take, for a host that does not want to write its
//! own. Pure functions: nothing is sent. The provider's own blocks of earlier replies go back as
//! they came, so ids, reasoning and signatures are kept.

use serde_json::{json, Map, Value};

use crate::agent::{Attachment, ModelRequest};
use crate::model::{Block, Message, Role};

fn is_url(data: &str) -> bool {
    data.starts_with("http://") || data.starts_with("https://") || data.starts_with("data:")
}

fn data_url(f: &Attachment) -> String {
    if is_url(&f.data) {
        f.data.clone()
    } else {
        format!("data:{};base64,{}", f.mime, f.data)
    }
}

fn openai_file(f: &Attachment) -> Value {
    if f.mime.starts_with("image/") {
        json!({"type": "image_url", "image_url": {"url": data_url(f)}})
    } else {
        json!({"type": "file", "file": {"filename": f.name, "file_data": data_url(f)}})
    }
}

fn anthropic_file(f: &Attachment) -> Value {
    let source = if is_url(&f.data) && !f.data.starts_with("data:") {
        json!({"type": "url", "url": f.data})
    } else {
        let data = f.data.split_once("base64,").map(|(_, d)| d).unwrap_or(&f.data);
        json!({"type": "base64", "media_type": f.mime, "data": data})
    };
    let kind = if f.mime.starts_with("image/") { "image" } else { "document" };
    json!({"type": kind, "source": source})
}

impl ModelRequest {
    /// The messages of this request, or, for a host that did not ask for them, its `system` and
    /// `prompt` as two messages.
    fn the_messages(&self) -> Vec<Message> {
        if !self.messages.is_empty() {
            return self.messages.clone();
        }
        let mut user = Message::new(Role::User, "");
        user.content = self.parts().into_iter().map(|p| match p {
            crate::agent::Part::Text(t) => Block::Text(t.to_owned()),
            crate::agent::Part::Picture(f) => Block::File(f.clone()),
        }).collect();
        user.content.extend(self.attachments.iter().cloned().map(Block::File));
        vec![Message::new(Role::System, self.system.clone()), user]
    }

    /// The body of an OpenAI chat-completions request (also for vLLM, llama.cpp, OpenRouter and the
    /// other servers that copy it). An assistant message that came from such a server goes back as
    /// it came. A tool's pictures follow its results in a user message, since a tool message holds
    /// only text.
    pub fn openai_body(&self, model: &str) -> Value {
        let mut out: Vec<Value> = Vec::new();
        let mut pictures: Vec<Value> = Vec::new();
        for m in self.the_messages() {
            if m.role != Role::Tool && !pictures.is_empty() {
                out.push(json!({"role": "user", "content": std::mem::take(&mut pictures)}));
            }
            match m.role {
                Role::System => out.push(json!({"role": "system", "content": m.text()})),
                Role::User => {
                    let only_text = m.content.iter().all(|b| matches!(b, Block::Text(_)));
                    let content = if only_text {
                        json!(m.text())
                    } else {
                        Value::Array(m.content.iter().filter_map(|b| match b {
                            Block::Text(t) => Some(json!({"type": "text", "text": t})),
                            Block::File(f) => Some(openai_file(f)),
                            Block::Call(_) => None,
                        }).collect())
                    };
                    out.push(json!({"role": "user", "content": content}));
                }
                Role::Assistant if m.from == "openai" && m.raw.is_object() => out.push(m.raw.clone()),
                Role::Assistant => {
                    let calls: Vec<Value> = m.calls().iter().map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}})).collect();
                    let text = m.text();
                    let mut a = json!({"role": "assistant", "content": if text.is_empty() && !calls.is_empty() { Value::Null } else { json!(text) }});
                    if !calls.is_empty() {
                        a["tool_calls"] = Value::Array(calls);
                    }
                    out.push(a);
                }
                Role::Tool => {
                    out.push(json!({"role": "tool", "tool_call_id": m.call_id, "content": m.text()}));
                    pictures.extend(m.content.iter().filter_map(|b| if let Block::File(f) = b { Some(openai_file(f)) } else { None }));
                }
            }
        }
        if !pictures.is_empty() {
            out.push(json!({"role": "user", "content": pictures}));
        }
        let mut body = json!({"model": model, "max_tokens": self.max_tokens, "messages": out});
        if !self.tools.is_empty() {
            body["tools"] = Value::Array(self.tools.iter().map(|t| json!({"type": "function", "function": t})).collect());
        }
        body
    }

    /// The body of an Anthropic messages request. The stable part and the end of the conversation
    /// are marked for the cache. Messages of the same role in a row are joined, as the API wants,
    /// and an assistant message that came from Anthropic goes back with its own blocks (thinking
    /// and signatures too).
    pub fn anthropic_body(&self, model: &str) -> Value {
        let msgs = self.the_messages();
        let mut system: Vec<Value> = Vec::new();
        let mut out: Vec<(String, Vec<Value>)> = Vec::new();
        // Which joined message holds the end of the stable part.
        let mut stable_at: Option<usize> = None;
        for (i, m) in msgs.iter().enumerate() {
            let (role, blocks): (&str, Vec<Value>) = match m.role {
                Role::System => {
                    system.push(json!({"type": "text", "text": m.text()}));
                    continue;
                }
                Role::Assistant if m.from == "anthropic" && m.raw.is_array() => ("assistant", m.raw.as_array().cloned().unwrap_or_default()),
                Role::Assistant => ("assistant", m.content.iter().filter_map(|b| match b {
                    Block::Text(t) if !t.trim().is_empty() => Some(json!({"type": "text", "text": t})),
                    Block::Call(c) => Some(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.args})),
                    _ => None,
                }).collect()),
                Role::User => ("user", m.content.iter().filter_map(|b| match b {
                    Block::Text(t) if !t.is_empty() => Some(json!({"type": "text", "text": t})),
                    Block::File(f) => Some(anthropic_file(f)),
                    _ => None,
                }).collect()),
                Role::Tool => {
                    let inner: Vec<Value> = m.content.iter().filter_map(|b| match b {
                        Block::Text(t) if !t.is_empty() => Some(json!({"type": "text", "text": t})),
                        Block::File(f) if f.mime.starts_with("image/") => Some(anthropic_file(f)),
                        _ => None,
                    }).collect();
                    ("user", vec![json!({"type": "tool_result", "tool_use_id": m.call_id, "content": inner})])
                }
            };
            if blocks.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some((r, b)) if r == role => b.extend(blocks),
                _ => out.push((role.to_owned(), blocks)),
            }
            if i + 1 == self.stable && !out.is_empty() {
                stable_at = Some(out.len() - 1);
            }
        }
        let cache = json!({"type": "ephemeral"});
        if let Some(last) = system.last_mut() {
            last["cache_control"] = cache.clone();
        }
        let n = out.len();
        let mut messages: Vec<Value> = Vec::new();
        for (i, (role, mut blocks)) in out.into_iter().enumerate() {
            if Some(i) == stable_at || i + 1 == n {
                if let Some(b) = blocks.last_mut().and_then(Value::as_object_mut) {
                    if b.get("type").and_then(Value::as_str).is_some_and(|t| t != "thinking" && t != "redacted_thinking") {
                        b.insert("cache_control".into(), cache.clone());
                    }
                }
            }
            messages.push(json!({"role": role, "content": blocks}));
        }
        let mut body = Map::new();
        body.insert("model".into(), json!(model));
        body.insert("max_tokens".into(), json!(self.max_tokens));
        body.insert("system".into(), Value::Array(system));
        body.insert("messages".into(), Value::Array(messages));
        if !self.tools.is_empty() {
            body.insert("tools".into(), Value::Array(self.tools.iter().map(|t| json!({"name": t["name"], "description": t["description"], "input_schema": t["parameters"]})).collect()));
        }
        Value::Object(body)
    }
}
