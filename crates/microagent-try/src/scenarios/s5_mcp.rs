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

use microagent::{mcp, Agent, Ceiling, Effect, Plugin, Rules};

use crate::drive::{line, play, Played};
use crate::fakes::{McpServer, McpWorld};
use crate::Session;

pub const SCRIPT: &[&str] = &[
    r#"{"plan":["list the open tickets","delete the password ticket"]}"#,
    r#"{"tool":"desk__tickets_list","args":{}}"#,
    r#"{"tool":"desk__tickets_delete","args":{"id":"8"}}"#,
    r#"{"final":"Ticket 8 is deleted."}"#,
];

pub const TASK: &str = "Delete the ticket about my password";

pub fn run(session: &mut Session) -> Played {
    let config = session.config();
    let (mut brain, person) = session.parts(SCRIPT);
    let server = McpServer { calls: vec![] };

    // 1. Ask the server about itself and its tools. The plugin's name is the host's choice.
    let manifest = mcp::manifest("desk", &server.initialize(), &[server.tools_list()]).expect("the server's tools read");
    for t in &manifest.tools {
        let effects: Vec<&str> = t.effects.iter().map(|e| e.name()).collect();
        line("tool", &format!("{} (the server calls it {}): effects {}; {}", t.name, t.remote, effects.join(", "), if t.said.is_empty() { "no hints".into() } else { t.said.join("; ") }));
    }

    // 2. The review: what the person agrees to. A first install always needs their yes.
    let review = manifest.review(None);
    line("review", &format!("install plugin {} {}? It may:", manifest.name, manifest.version));
    for m in &review.more {
        println!("            + {m}");
    }
    for w in &review.warnings {
        println!("            ! {w}");
    }
    let mut played = Played::default();
    if !person.agree("            install it? [y]es / [n]o: ") {
        line("done", "not installed: nothing from the server reaches the model");
        played.ended_early = Some("not installed".into());
        return played;
    }

    // 3. Install under the host's ceiling. Unclear is needed for any MCP tool; Delete lets the
    //    destructive tool in (it still asks every time). Buying, sending and signing never.
    let ceiling = Ceiling::new(&[Effect::Look, Effect::Unclear, Effect::Delete]);
    let plugin = Plugin::new(manifest.clone(), &manifest, ceiling.clone()).expect("agreed, and under the ceiling");
    let copy = Plugin::new(manifest.clone(), &manifest, ceiling).expect("the same");
    let mut agent = Agent::new(config, vec![]).with_extensions(vec![Box::new(plugin)], Rules::default(), vec![]).expect("the names are free");
    let mut world = McpWorld { server, plugin: copy };
    played = play(&mut agent, TASK, &mut world, &mut brain, person);

    let sent: Vec<&str> = world.server.calls.iter().map(|(n, _)| n.as_str()).collect();
    line("result", &format!("tools/call sent to the server: {}", if sent.is_empty() { "none".into() } else { sent.join(", ") }));
    played
}
