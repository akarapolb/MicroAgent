//! How the tools are shown to the model and its replies are read: a part the host can swap.
//!
//! [`TextProtocol`] is today's way and the default: the model writes one JSON object as text.
//! [`NativeProtocol`] uses the provider's own tool calls. Both pass the same tests. A plugin
//! cannot change the protocol; only the host sets it, with [`crate::Agent::with_protocol`].

use serde_json::{json, Value};

use crate::agent::{ASK_USER, DELEGATE, REMEMBER, USE_SKILL};
use crate::model::{Call, Reply};
use crate::tool::Tool;

/// The name of the tool [`NativeProtocol`] gives the model for proposing a plan.
pub const PROPOSE_PLAN: &str = "propose_plan";

/// What the agent allows now, for writing the instructions and reading a reply.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Form<'a> {
    /// The tools the model may call, each with whether it is an extension's (whose risk is judged
    /// call by call, so it is not shown).
    pub tools: Vec<(&'a Tool, bool)>,
    pub chat: bool,
    pub require_plan: bool,
    pub look_first: bool,
    pub small_edits: u32,
    pub max_plan_steps: usize,
    pub max_batch: usize,
    /// Whether skills can be loaded and questions asked.
    pub skills: bool,
    pub questions: bool,
}

impl Form<'_> {
    fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().map(|(t, _)| *t).find(|t| t.name == name)
    }

    /// What may come before the plan, in words.
    fn free_before_plan(&self) -> String {
        let mut free: Vec<String> = Vec::new();
        if self.look_first {
            free.push("look with the read-only tools below".into());
            if self.skills {
                free.push("load skills".into());
            }
            if self.questions {
                free.push("ask the person questions".into());
            }
        }
        if self.small_edits > 0 {
            free.push(format!("make up to {} small changes that need no plan", self.small_edits));
        }
        match free.as_slice() {
            [only] => only.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            [] => String::new(),
        }
    }
}

/// What the model wants to do, as a protocol read it. Arguments are as the model gave them: the
/// agent checks them against the tool.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Move {
    Plan(Vec<String>),
    /// A plan with the places it acts on beside its steps ([`crate::PlanPlace`]), which the person
    /// may allow with the plan.
    PlanWith { steps: Vec<String>, places: Vec<crate::PlanPlace> },
    Call { name: String, args: Value },
    /// Several calls at once (only when [`crate::Config::max_batch`] allows).
    Calls(Vec<(String, Value)>),
    /// The end: its words, and the whole reply as JSON (`{"final": ..}` and anything beside it).
    Final { text: String, data: Value },
}

/// How tools are shown and replies read. One per agent, set by the host.
pub trait Protocol: Send + Sync {
    fn name(&self) -> &str;

    /// Whether the tools go to the provider as native tools ([`crate::ModelRequest::tools`]). The
    /// agent then also gives messages, since native calls need them.
    fn native(&self) -> bool;

    /// The part of the instructions that says how to reply: with a call, a plan or the end, and,
    /// when tools are not native, the tools.
    fn how_to_reply(&self, form: &Form) -> String;

    /// The tools for the provider, when they are native.
    fn tools(&self, form: &Form) -> Vec<Value> {
        let _ = form;
        Vec::new()
    }

    /// Reads a reply.
    fn read(&self, reply: &Reply, form: &Form) -> Result<Move, String>;

    /// What the model is told after a reply that could not be used, after the reason.
    fn try_again(&self) -> &str;
}

/// Today's way: one JSON object as text. Also takes native calls, read as the same JSON.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextProtocol;

/// The provider's own tool calls. A plan is a call to `propose_plan`; the end is a reply in words
/// with no call. A model that writes the JSON of the text form instead is understood too.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeProtocol;

impl Protocol for TextProtocol {
    fn name(&self) -> &str {
        "text"
    }

    fn native(&self) -> bool {
        false
    }

    fn how_to_reply(&self, f: &Form) -> String {
        let mut s = String::new();
        if f.chat {
            s.push_str("You talk with a person and do what they ask, one step at a time. The conversation so far is below; what the person said last is what to answer now. Reply with exactly one JSON object and nothing else: no code fences, no explanation.\n");
        } else {
            s.push_str("You carry out a task one step at a time. Reply with exactly one JSON object and nothing else: no code fences, no explanation.\n");
        }
        if f.require_plan && (f.look_first || f.small_edits > 0) {
            s.push_str(&format!(
                "Until the plan is approved you may {}. Anything else needs a plan first: reply {{\"plan\":[\"short step\", ...]}} with at most {} steps; it is carried out once the person approves it.\nEach reply is one tool call, a plan or the end:\n",
                f.free_before_plan(),
                f.max_plan_steps
            ));
        } else if f.require_plan {
            s.push_str(&format!("First reply: {{\"plan\":[\"short step\", ...]}} with at most {} steps.\nAfter the plan is approved, each reply is one tool call or the end:\n", f.max_plan_steps));
        } else {
            s.push_str("Each reply is a plan, one tool call, or the end:\n  {\"plan\":[\"short step\", ...]}\n");
        }
        for (t, ext) in &f.tools {
            s.push_str(&if *ext { t.describe_with(None) } else { t.describe() });
            s.push('\n');
        }
        if f.max_batch > 1 {
            s.push_str(&format!("  {{\"tools\":[{{\"tool\":\"<name>\",\"args\":{{...}}}}, ...]}}  up to {} calls at once, only for calls that do not need each other's results\n", f.max_batch));
        }
        s.push_str(if f.chat { "  {\"final\":\"your reply to the person: an answer, your questions, or what was done\"}\n" } else { "  {\"final\":\"one or two sentences on what was done\"}\n" });
        s
    }

    fn read(&self, reply: &Reply, f: &Form) -> Result<Move, String> {
        if !reply.calls.is_empty() {
            return read_text(&calls_json(&reply.calls), f);
        }
        read_text(&reply.text, f)
    }

    fn try_again(&self) -> &str {
        "Reply with one JSON object."
    }
}

impl Protocol for NativeProtocol {
    fn name(&self) -> &str {
        "native"
    }

    fn native(&self) -> bool {
        true
    }

    fn how_to_reply(&self, f: &Form) -> String {
        let mut s = String::from(if f.chat {
            "You talk with a person and do what they ask, one step at a time, using the tools you are given. The conversation so far is below; what the person said last is what to answer now.\n"
        } else {
            "You carry out a task one step at a time, using the tools you are given.\n"
        });
        if f.require_plan && (f.look_first || f.small_edits > 0) {
            s.push_str(&format!("Until the plan is approved you may {}. Anything else needs a plan first: call {PROPOSE_PLAN} with at most {} short steps; it is carried out once the person approves it.\n", f.free_before_plan(), f.max_plan_steps));
        } else if f.require_plan {
            s.push_str(&format!("First call {PROPOSE_PLAN} with at most {} short steps. Other tools work once the person approves the plan.\n", f.max_plan_steps));
        }
        s.push_str(&if f.max_batch > 1 { format!("Call up to {} tools at once, only when they do not need each other's results.\n", f.max_batch) } else { "Call one tool at a time.\n".to_owned() });
        s.push_str(if f.chat {
            "When you are done, reply in words without calling a tool: your reply to the person, an answer, your questions, or what was done.\n"
        } else {
            "When you are done, reply in words without calling a tool: one or two sentences on what was done.\n"
        });
        s
    }

    fn tools(&self, f: &Form) -> Vec<Value> {
        let mut out: Vec<Value> = f.tools.iter().map(|(t, _)| t.schema()).collect();
        if f.require_plan {
            let mut plan = json!({"name": PROPOSE_PLAN, "description": "Propose the plan for the person to approve.", "parameters": {"type": "object", "properties": {"steps": {"type": "array", "items": {"type": "string"}, "description": "Short steps, in order"}}, "required": ["steps"]}});
            if f.tools.iter().any(|(_, ext)| *ext) {
                plan["parameters"]["properties"]["places"] = json!({"type": "array", "description": "Where the plan acts, for the person to allow with it: only acting, making and changing", "items": {"type": "object", "properties": {"tool": {"type": "string"}, "place": {"type": "string"}, "effects": {"type": "array", "items": {"type": "string", "enum": ["act", "make", "change"]}}}, "required": ["tool", "place", "effects"]}});
            }
            out.push(plan);
        }
        out
    }

    fn read(&self, reply: &Reply, f: &Form) -> Result<Move, String> {
        if let Some(p) = reply.calls.iter().find(|c| c.name == PROPOSE_PLAN) {
            if reply.calls.len() > 1 {
                return Err(format!("{PROPOSE_PLAN} goes alone, without other calls"));
            }
            return plan_of(&p.args["steps"], &p.args["places"]);
        }
        if !reply.calls.is_empty() {
            return read_text(&calls_json(&reply.calls), f);
        }
        let text = crate::agent::strip_thinking(&reply.text).trim().to_owned();
        if text.is_empty() {
            return Err("the reply was empty".into());
        }
        // A model that wrote the text form's JSON instead.
        if text.starts_with('{') && text.ends_with('}') {
            if let Ok(m) = read_text(&text, f) {
                return Ok(m);
            }
        }
        Ok(Move::Final { data: json!({ "final": text }), text })
    }

    fn try_again(&self) -> &str {
        "Call a tool, or reply in words when you are done."
    }
}

/// Native calls as the text form's JSON: what the old prompt shows for them.
pub(crate) fn calls_json(calls: &[Call]) -> String {
    let one = |c: &Call| json!({"tool": c.name, "args": c.args});
    match calls {
        [c] => one(c).to_string(),
        many => json!({"tools": many.iter().map(one).collect::<Vec<_>>()}).to_string(),
    }
}

fn plan_of(plan: &Value, places: &Value) -> Result<Move, String> {
    let steps: Vec<String> = plan
        .as_array()
        .ok_or("the plan must be a list of steps")?
        .iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if steps.is_empty() {
        return Err("a plan needs at least one step".into());
    }
    let places = crate::plan::places_of(places)?;
    if places.is_empty() {
        return Ok(Move::Plan(steps));
    }
    Ok(Move::PlanWith { steps, places })
}

/// The text form: one JSON object, found in the text and read.
fn read_text(text: &str, f: &Form) -> Result<Move, String> {
    let clean = crate::agent::strip_thinking(text);
    let v = crate::agent::first_action_object(&clean)?;
    if let Some(plan) = v.get("plan") {
        return plan_of(plan, &v["places"]);
    }
    if let Some(fin) = v.get("final") {
        return Ok(Move::Final { text: fin.as_str().map(str::to_owned).unwrap_or_else(|| fin.to_string()), data: v.clone() });
    }
    if let Some(list) = v.get("tools") {
        if f.max_batch <= 1 {
            return Err(r#"one tool call per reply: {"tool":"<name>","args":{...}}"#.into());
        }
        let list = list.as_array().ok_or(r#"tools must be a list of {"tool":"<name>","args":{...}}"#)?;
        if list.is_empty() {
            return Err("tools is empty; name at least one call".into());
        }
        if list.len() > f.max_batch {
            return Err(format!("at most {} calls at once", f.max_batch));
        }
        let mut calls = Vec::new();
        for item in list {
            let (name, args) = read_call(item, f)?;
            if [REMEMBER, USE_SKILL, ASK_USER].contains(&name.as_str()) {
                return Err(format!("{name} goes in a reply of its own, not in a list of calls"));
            }
            calls.push((name, args));
        }
        return Ok(if calls.len() == 1 {
            let (name, args) = calls.remove(0);
            Move::Call { name, args }
        } else {
            Move::Calls(calls)
        });
    }
    let (name, args) = read_call(&v, f)?;
    Ok(Move::Call { name, args })
}

/// One `{"tool": .., "args": {..}}` object: the tool must exist; its arguments are checked.
fn read_call(v: &Value, f: &Form) -> Result<(String, Value), String> {
    // Where the tool's name is. Models don't always say "tool": some write "name" (or
    // "tool_name", "function", "action"), some write {"<tool>": {..args..}}. Those are
    // taken only when the value really is one of the tools, so an argument that happens
    // to be called "name" is never mistaken for one.
    let is_tool = |n: &str| f.tool(n).is_some();
    let (name, key, wrapped): (&str, &str, Option<&Value>) = if let Some(n) = v.get("tool").and_then(Value::as_str) {
        (n, "tool", None)
    } else if let Some((k, n)) = ["name", "tool_name", "function", "action"].iter().find_map(|k| v.get(*k).and_then(Value::as_str).filter(|n| is_tool(n)).map(|n| (*k, n))) {
        (n, k, None)
    } else if let Some((n, inner)) = v.as_object().and_then(|o| o.iter().find(|(k, val)| val.is_object() && is_tool(k))) {
        (n.as_str(), n.as_str(), Some(inner))
    } else if let Some(n) = tool_named_by_args(v, f) {
        // No name anywhere, only arguments: the one tool they fit.
        (n, "", None)
    } else {
        return Err(r#"the reply named no tool, plan or final. Reply with exactly one of {"plan":["step", ...]}, {"tool":"<name>","args":{...}} or {"final":"what was done"}"#.into());
    };
    let tool = f.tool(name).ok_or_else(|| {
        let names: Vec<&str> = f.tools.iter().map(|(t, _)| t.name.as_str()).collect();
        format!("there is no tool called {name}; the tools are {}", names.join(", "))
    })?;
    // Some models put the arguments next to the tool name instead of inside `args`, or split
    // them between the two: take both, with `args` winning.
    let mut given = serde_json::Map::new();
    if let Some(Value::Object(inner)) = wrapped {
        for (k, val) in inner {
            given.insert(k.clone(), val.clone());
        }
    } else if let Value::Object(o) = v {
        for (k, val) in o {
            if k != key && k != "args" {
                given.insert(k.clone(), val.clone());
            }
        }
    }
    if let Some(Value::Object(a)) = v.get("args").or_else(|| wrapped.and_then(|w| w.get("args"))) {
        for (k, val) in a {
            given.insert(k.clone(), val.clone());
        }
    }
    given.remove("args");
    Ok((tool.name.clone(), Value::Object(given)))
}

/// For a reply that gives arguments but no tool name (`{"args":{"query":"x","limit":8}}`): the
/// single visible tool whose required arguments are all present and which declares every argument
/// given. Two tools fitting, or none, is no match, so a guess is never made between tools.
fn tool_named_by_args<'a>(v: &Value, f: &'a Form) -> Option<&'a str> {
    let given: Vec<&str> = match v.get("args") {
        Some(Value::Object(a)) if !a.is_empty() => a.keys().map(String::as_str).collect(),
        _ => return None,
    };
    let mut fits = f.tools.iter().map(|(t, _)| *t).filter(|t| {
        t.name != DELEGATE
            && t.name != REMEMBER
            && t.name != USE_SKILL
            && t.args.iter().filter(|a| a.required).all(|a| given.contains(&a.name.as_str()))
            && given.iter().all(|g| t.args.iter().any(|a| a.name == *g))
    });
    let first = fits.next()?;
    fits.next().is_none().then_some(first.name.as_str())
}
