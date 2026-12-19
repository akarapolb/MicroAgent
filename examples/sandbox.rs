//! A host that runs a plugin's code in its own sandbox. The library says which call may run, with
//! what and within which limits; the host runs it. A real host would use WebAssembly or another
//! process. This one runs a tiny language of its own, which can do nothing but count, and can
//! reach the network only where the manifest says and the person agreed.
//!
//! `cargo run --example sandbox`

use std::collections::HashMap;

use microagent::{Agent, Answer, Ceiling, Config, Limits, Manifest, Marks, Plugin, Rules, Run, Sandbox, Step};
use serde_json::Value;

const MANIFEST: &str = r#"{
  "name": "vat",
  "version": "1.0.0",
  "description": "Work out Thai VAT.",
  "tools": [
    { "name": "add_vat", "description": "The amount with 7% VAT", "effects": ["look"],
      "args": [{ "name": "amount", "kind": "number", "description": "The amount before VAT, in baht" }] },
    { "name": "spin", "description": "A tool that never ends", "effects": ["look"] },
    { "name": "rates", "description": "Today's rates from the web", "effects": ["look"] }
  ]
}"#;

/// The plugin's code, kept by the host next to the manifest the person agreed to.
fn code() -> HashMap<&'static str, &'static str> {
    HashMap::from([
        ("add_vat", "arg:amount 1.07 * round2 say:With_VAT: show say:baht"),
        ("spin", "1 again"),
        ("rates", "net:rates.example.com"),
    ])
}

/// The host's sandbox: a stack of numbers, a few words, and fuel that runs out.
struct Tally {
    code: HashMap<&'static str, &'static str>,
}

impl Sandbox for Tally {
    fn run(&mut self, run: &Run<'_>) -> Result<String, String> {
        let program = self.code.get(run.tool.remote.as_str()).ok_or("this plugin has no code for that tool")?;
        let words: Vec<&str> = program.split_whitespace().collect();
        // One step a microsecond, roughly: the host's own way to keep within the time limit.
        let mut fuel = run.limits.ms * 1_000;
        let (mut stack, mut said, mut at) = (Vec::<f64>::new(), Vec::<String>::new(), 0);
        while at < words.len() {
            fuel = fuel.checked_sub(1).ok_or(format!("stopped: it ran longer than {} ms", run.limits.ms))?;
            let w = words[at];
            at += 1;
            let mut pop = || stack.pop().ok_or("the code is broken");
            match w {
                "*" => {
                    let (b, a) = (pop()?, pop()?);
                    stack.push(a * b);
                }
                "round2" => {
                    let a = pop()?;
                    stack.push((a * 100.0).round() / 100.0);
                }
                "show" => {
                    let a = pop()?;
                    said.push(format!("{a:.2}"));
                }
                "again" => at = 0,
                _ if w.starts_with("arg:") => stack.push(run.args.get(&w[4..]).and_then(Value::as_f64).ok_or("a number is missing")?),
                _ if w.starts_with("say:") => said.push(w[4..].replace('_', " ")),
                _ if w.starts_with("net:") => {
                    // Only what the manifest names, which the person agreed to.
                    let want = format!("network: {}", &w[4..]);
                    if !run.plugin.needs.contains(&want) {
                        return Err(format!("refused: it tried to reach {}, which it never asked for", &w[4..]));
                    }
                    return Err("this example has no network".into());
                }
                n => stack.push(n.parse().map_err(|_| format!("unknown word {n}"))?),
            }
        }
        Ok(said.join(" "))
    }
}

fn main() {
    let manifest = Manifest::parse(MANIFEST).expect("a good manifest");
    let agreed = manifest.clone();
    // Not signed by anyone this app knows: the lowest ceiling, looking only.
    let plugin = Plugin::new(manifest.clone(), &agreed, Ceiling::lowest()).expect("it only looks");
    // The host keeps its own copy to run calls with; the agent judges them with the other.
    let runner = Plugin::new(manifest, &agreed, Ceiling::lowest()).expect("it only looks");
    let mut sandbox = Tally { code: code() };
    let limits = Limits::new(50, 16 * 1024 * 1024, 2_000);

    let mut agent = Agent::new(Config { chat: true, ..Config::default() }, vec![]).with_extensions(vec![Box::new(plugin)], Rules::default(), vec![]).expect("names are free");
    let mut script = vec![
        r#"{"plan":["work out the VAT","try the other tools"]}"#,
        r#"{"tool":"vat__add_vat","args":{"amount":1200}}"#,
        r#"{"tool":"vat__spin","args":{}}"#,
        r#"{"tool":"vat__rates","args":{}}"#,
        r#"{"final":"1,200 baht is 1,284 baht with VAT."}"#,
    ];
    script.reverse();

    let mut step = agent.say_marked("What is 1,200 baht with VAT?", "", Some(Marks::none()));
    loop {
        step = match step {
            Step::Ask(_) => agent.reply(script.pop().unwrap_or(r#"{"final":"done"}"#)),
            Step::Plan(_) => agent.approve_plan(true),
            Step::Run(call) => {
                let out = runner.run_in(&mut sandbox, &call, &limits);
                println!("ran:  {} -> {}{}", call.name, if out.ok { "" } else { "failed: " }, out.text);
                agent.result(call.id, out)
            }
            Step::Approve(a) => {
                // After the plugin's first answer, which is private, its calls ask every time.
                println!("ask:  {}: {}", a.judged.judgement.title, a.why);
                agent.decide(a.id, Answer::Once).expect("offered")
            }
            Step::Done(o) => {
                println!("done: {}", o.summary);
                break;
            }
            _ => agent.unsupported(),
        };
    }
}
