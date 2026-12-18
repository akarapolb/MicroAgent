//! Installs a plugin from its manifest, shows the person what they agree to, and lets a scripted
//! model use it. The host carries out the call; the kernel decides whether it may.
//!
//! `cargo run --example plugin`

use microagent::{Agent, Answer, Ceiling, Config, Effect, Extension, Manifest, Marks, Plugin, Rules, Step, ToolOutput};

const MANIFEST: &str = r#"{
  "name": "ledger",
  "version": "1.0.0",
  "description": "Look up and update invoices in the company ledger.",
  "needs": ["network: ledger.example.com"],
  "tools": [
    { "name": "find", "description": "Find an invoice by number", "effects": ["look"],
      "args": [{ "name": "number", "kind": "text", "description": "The invoice number" }] },
    { "name": "mark_paid", "description": "Mark an invoice as paid", "effects": ["change"],
      "place": "https://ledger.example.com", "args": [{ "name": "number", "kind": "text" }] }
  ]
}"#;

fn main() {
    let manifest = Manifest::parse(MANIFEST).expect("a good manifest");

    // The person agrees at install. The host stores what they agreed to.
    let review = manifest.review(None);
    println!("Install the plugin {}? It may:", manifest.name);
    for line in &review.more {
        println!("  - {line}");
    }
    let agreed = manifest.clone();

    // The host's ceiling: this app lets plugins look and change, never buy, send or delete.
    let plugin = Plugin::new(manifest, &agreed, Ceiling::new(&[Effect::Look, Effect::Act, Effect::Change])).expect("agreed, and under the ceiling");
    println!("installed as {}", plugin.info().name);

    let mut agent = Agent::new(Config { chat: true, ..Config::default() }, vec![]).with_extensions(vec![Box::new(plugin)], Rules::default(), vec![]).expect("names are free");
    let mut script = vec![
        r#"{"plan":["find invoice 7","mark it paid"]}"#,
        r#"{"tool":"ledger__find","args":{"number":"7"}}"#,
        r#"{"tool":"ledger__mark_paid","args":{"number":"7"}}"#,
        r#"{"final":"Invoice 7 is marked paid."}"#,
    ];
    script.reverse();

    let mut step = agent.say_marked("Mark invoice 7 paid", "", Some(Marks::none()));
    loop {
        step = match step {
            Step::Ask(_) => agent.reply(script.pop().unwrap_or(r#"{"final":"done"}"#)),
            Step::Plan(plan) => {
                println!("plan: {}", plan.join(" / "));
                agent.approve_plan(true)
            }
            Step::Run(call) => {
                let j = call.judged.as_ref().expect("judged by the kernel");
                println!("run:      {} ({}, {:?})", j.judgement.title, j.extension, j.verdict.level);
                // The host carries out the plugin's call, here with a made-up ledger.
                agent.result(call.id, ToolOutput::ok("Invoice 7: 1,200 THB, open."))
            }
            Step::Approve(a) => {
                let j = &a.judged.judgement;
                println!("ask:      {} at {}: {}", j.title, j.place, a.why);
                for f in &j.facts {
                    println!("          {}: {}", f.name, f.value);
                }
                agent.decide(a.id, Answer::Once).expect("offered")
            }
            Step::Done(o) => {
                println!("done:     {}", o.summary);
                break;
            }
            _ => agent.unsupported(),
        };
    }
}
