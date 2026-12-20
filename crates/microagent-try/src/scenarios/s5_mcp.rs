//! 5. Installing a plugin from an MCP server.
//!
//! The host talks to the server (here a fake one in memory): `initialize`, then `tools/list`.
//! `mcp::manifest` turns the answers into a manifest, and `Manifest::review` says what the person
//! agrees to, with warnings. The library trusts nothing the server says about itself:
//! - every tool is "unclear", so each call asks; a `readOnlyHint` is shown, never trusted;
//! - a `destructiveHint` makes a tool stricter, so it is taken: that tool asks every time;
//! - a description with orders for the model in it is warned about;
//! - the server's own `instructions` are not used at all.
//!
//! The host's ceiling says which effects a plugin may have at all; a plugin cannot raise it.

use microagent::{mcp, Agent, Ceiling, Effect, Extension, Manifest, Plugin, Tool};

use crate::drive::{Played, World};
use crate::fakes::{McpServer, McpWorld};
use crate::setup::{world_as, Install, Setup};

pub const SCRIPT: &[&str] = &[
    r#"{"plan":["list the open tickets","delete the password ticket"]}"#,
    r#"{"tool":"desk__tickets_list","args":{}}"#,
    r#"{"tool":"desk__tickets_delete","args":{"id":"8"}}"#,
    r#"{"final":"Ticket 8 is deleted."}"#,
];

pub const TASK: &str = "Delete the ticket about my password";

/// The host's ceiling. Unclear is needed for any MCP tool; Delete lets the destructive tool in
/// (it still asks every time). Buying, sending and signing never.
fn ceiling() -> Ceiling {
    Ceiling::new(&[Effect::Look, Effect::Unclear, Effect::Delete])
}

fn plugin(manifest: &Manifest) -> Plugin {
    // The person agreed to this manifest at install, so it is also the one agreed to.
    Plugin::new(manifest.clone(), manifest, ceiling()).expect("agreed, and under the ceiling")
}

pub fn setup() -> Setup {
    // 1. Ask the server about itself and its tools. The plugin's name is the host's choice.
    let server = McpServer { calls: vec![] };
    let manifest = mcp::manifest("desk", &server.initialize(), &[server.tools_list()]).expect("the server's tools read");

    // 2. The review: what the person agrees to. A first install always needs their yes.
    let review = manifest.review(None);
    let mut lines = vec![format!("install plugin {} {} from an MCP server?", manifest.name, manifest.version)];
    lines.extend(review.more.iter().map(|m| format!("it may: {m}")));

    // 3. Installed under the host's ceiling, if the person says yes.
    let world = McpWorld { server, plugin: plugin(&manifest) };
    Setup {
        task: TASK,
        script: SCRIPT,
        tools: Vec::<Tool>::new,
        extensions: Box::new(move || vec![Box::new(plugin(&manifest)) as Box<dyn Extension>]),
        world: Box::new(world),
        install: Some(Install { lines, warnings: review.warnings }),
        restart_at: None,
        result,
    }
}

pub fn result(world: &dyn World, _: &Played, _: &Agent) -> String {
    let sent: Vec<&str> = world_as::<McpWorld>(world).server.calls.iter().map(|(n, _)| n.as_str()).collect();
    format!("tools/call sent to the server: {}", if sent.is_empty() { "none".into() } else { sent.join(", ") })
}
