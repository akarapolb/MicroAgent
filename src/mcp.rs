//! Tools from an MCP server, as a plugin.
//!
//! The library talks to no server. The host starts or reaches the server, sends `initialize` and
//! `tools/list` (every page), and passes the results in; [`manifest`] turns them into a
//! [`Manifest`] the person reviews like any other. When the model calls one of its tools, the
//! host sends `tools/call` with [`call`] and passes the server's answer back through [`output`].
//!
//! What the server says about its tools is shown, never trusted: every tool's effect is
//! [`Effect::Unclear`](crate::Effect::Unclear), so each call asks, and a `readOnlyHint` cannot make it free. Only a hint
//! that makes a tool stricter (`destructiveHint: true`) is taken at its word. A host that wants a
//! tool to run freely decides so itself, by giving that tool its effects before the review.
//! The server's `instructions` are not used: they are words from outside, not the person's.
//!
//! ```
//! use microagent::{mcp, Ceiling, Effect, Plugin};
//! use serde_json::json;
//! let server = json!({"serverInfo": {"name": "weather", "version": "2.1.0"}});
//! let page = json!({"tools": [{"name": "get.forecast", "description": "Get the forecast for a city",
//!     "inputSchema": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]},
//!     "annotations": {"readOnlyHint": true}}]});
//! let manifest = mcp::manifest("weather", &server, &[page]).unwrap();
//! assert_eq!(manifest.tools[0].name, "get_forecast");
//! assert_eq!(manifest.tools[0].remote, "get.forecast");
//! assert_eq!(manifest.tools[0].effects, [Effect::Unclear], "it says it only reads; it still asks");
//! let plugin = Plugin::new(manifest.clone(), &manifest, Ceiling::new(&[Effect::Look, Effect::Unclear])).unwrap();
//! assert_eq!(plugin.remote_of("weather__get_forecast"), Some("get.forecast"));
//! ```

use serde_json::{json, Map, Value};

use crate::gate::Marks;
use crate::plugin::{Manifest, ManifestError};
use crate::tool::{ToolCall, ToolOutput};
use crate::Plugin;

/// Turns what an MCP server said into a manifest. `name` is the plugin's name, chosen by the host
/// (not by the server, which may call itself anything); `server` is the `initialize` result (or
/// `Null`); `pages` are the `tools/list` results, one for each page. A tool whose name or
/// arguments cannot be read gives an error naming it, never a guess.
pub fn manifest(name: &str, server: &Value, pages: &[Value]) -> Result<Manifest, ManifestError> {
    let info = server.get("serverInfo");
    let said = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let version = said("version").unwrap_or("unknown");
    let description = match said("name") {
        Some(n) => format!("Tools from the MCP server {n}"),
        None => "Tools from an MCP server".to_owned(),
    };
    let mut tools: Vec<Value> = Vec::new();
    let mut names: Vec<(String, String)> = Vec::new();
    for (p, page) in pages.iter().enumerate() {
        let list = page.get("tools").and_then(Value::as_array).ok_or_else(|| err(&format!("pages[{p}].tools"), "must be a list"))?;
        for (i, t) in list.iter().enumerate() {
            let at = format!("pages[{p}].tools[{i}]");
            let o = t.as_object().ok_or_else(|| err(&at, "must be an object"))?;
            let remote = o.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| err(&format!("{at}.name"), "is missing"))?;
            let local = tool_name(remote, name.len());
            if let Some((_, other)) = names.iter().find(|(l, _)| *l == local) {
                return Err(err(&format!("{at}.name"), &format!("{remote:?} would have the same name as {other:?}: {local}")));
            }
            names.push((local.clone(), remote.to_owned()));
            tools.push(tool(o, &local, remote, &at)?);
        }
    }
    let m = json!({"name": name, "version": version, "description": description, "tools": tools});
    Manifest::from_json(&m)
}

fn err(at: &str, why: &str) -> ManifestError {
    ManifestError { at: at.to_owned(), why: why.to_owned() }
}

/// A name the model can call: letters, digits, `_` and `-`, with no `__`, and with the plugin's
/// name at most 64 characters. Anything else becomes `_`.
fn tool_name(remote: &str, plugin_len: usize) -> String {
    let mut out = String::new();
    for c in remote.chars() {
        let c = if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' };
        if c == '_' && out.ends_with('_') {
            continue;
        }
        out.push(c);
    }
    let room = 64usize.saturating_sub(plugin_len + 2).max(1);
    out.truncate(room);
    out
}

fn tool(o: &Map<String, Value>, local: &str, remote: &str, at: &str) -> Result<Value, ManifestError> {
    let description = o.get("description").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("No description given");
    let schema = o.get("inputSchema").cloned().unwrap_or(Value::Null);
    let required: Vec<&str> = schema.get("required").and_then(Value::as_array).map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut args = Vec::new();
    if let Some(props) = schema.get("properties") {
        let props = props.as_object().ok_or_else(|| err(&format!("{at}.inputSchema.properties"), "must be an object"))?;
        for (k, v) in props {
            let kind = match v.get("type").and_then(Value::as_str) {
                Some("string") => "text",
                Some("number" | "integer") => "number",
                Some("boolean") => "bool",
                Some("array") => "list",
                Some("object") => "object",
                _ => "any",
            };
            let help = v.get("description").and_then(Value::as_str).unwrap_or("");
            args.push(json!({"name": k, "kind": kind, "required": required.contains(&k.as_str()), "description": help}));
        }
    }
    // What the server says about the tool: shown, and taken at its word only when it is stricter.
    let hint = |k: &str| o.get("annotations").and_then(|a| a.get(k)).and_then(Value::as_bool);
    let mut effects = vec!["unclear"];
    let mut said = Vec::new();
    if hint("readOnlyHint") == Some(true) {
        said.push("the server says it only reads");
    }
    if hint("destructiveHint") == Some(true) {
        said.push("the server says it may delete or overwrite");
        effects.push("delete");
    }
    if hint("openWorldHint") == Some(true) {
        said.push("the server says it reaches places outside this app");
    }
    Ok(json!({"name": local, "remote": remote, "description": description, "effects": effects, "said": said, "args": args}))
}

/// The `params` of a `tools/call` request for a call the kernel judged as this plugin's: the
/// server's own name for the tool and the arguments. `None` when the call is not one of the
/// plugin's tools, or was not judged as the plugin's, so the host sends nothing.
pub fn call(plugin: &Plugin, call: &ToolCall) -> Option<Value> {
    let judged = call.judged.as_ref()?;
    if judged.extension != plugin.name() {
        return None;
    }
    let remote = plugin.remote_of(&call.name)?;
    Some(json!({"name": remote, "arguments": call.args}))
}

/// The server's `tools/call` result as a tool's output: its text parts, a line for each picture,
/// link or file it gave, and its structured content when there is no text. Marked as outside and
/// private, whatever the server says. Pictures are named, not kept.
pub fn output(result: &Value) -> ToolOutput {
    let mut lines: Vec<String> = Vec::new();
    for part in result.get("content").and_then(Value::as_array).into_iter().flatten() {
        let s = |k: &str| part.get(k).and_then(Value::as_str).unwrap_or("");
        match s("type") {
            "text" => lines.push(s("text").to_owned()),
            "image" => lines.push(format!("[a picture, {}]", s("mimeType"))),
            "audio" => lines.push(format!("[a sound, {}]", s("mimeType"))),
            "resource_link" => lines.push(format!("[a link: {}]", s("uri"))),
            "resource" => {
                let r = part.get("resource").unwrap_or(&Value::Null);
                match r.get("text").and_then(Value::as_str) {
                    Some(t) => lines.push(t.to_owned()),
                    None => lines.push(format!("[a file: {}]", r.get("uri").and_then(Value::as_str).unwrap_or(""))),
                }
            }
            other => lines.push(format!("[a part of a kind this version does not read: {other}]")),
        }
    }
    if lines.iter().all(|l| l.trim().is_empty()) {
        lines.clear();
        if let Some(sc) = result.get("structuredContent") {
            lines.push(sc.to_string());
        }
    }
    let text = lines.join("\n");
    let failed = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let out = if failed { ToolOutput::error(if text.is_empty() { "the server gave an error".to_owned() } else { text }) } else { ToolOutput::ok(text) };
    out.marked(Marks::both())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_model_can_call() {
        assert_eq!(tool_name("get.forecast", 7), "get_forecast");
        assert_eq!(tool_name("a__b//c", 7), "a_b_c");
        assert_eq!(tool_name("search-web", 7), "search-web");
        assert_eq!(tool_name(&"x".repeat(100), 10).len(), 52);
    }

    #[test]
    fn output_reads_every_part() {
        let r = json!({"content": [{"type": "text", "text": "12 C"}, {"type": "image", "data": "AAAA", "mimeType": "image/png"}, {"type": "resource_link", "uri": "file:///a.txt"}]});
        let out = output(&r);
        assert!(out.ok);
        assert_eq!(out.text, "12 C\n[a picture, image/png]\n[a link: file:///a.txt]");
        assert_eq!(out.marks, Some(Marks::both()));
        assert!(out.pictures.is_empty(), "pictures are named, not kept");
        let failed = output(&json!({"content": [{"type": "text", "text": "no such city"}], "isError": true}));
        assert!(!failed.ok);
        assert_eq!(output(&json!({"content": [], "structuredContent": {"t": 12}})).text, r#"{"t":12}"#);
    }
}
