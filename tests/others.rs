//! Part 12: plugins from others. Trust that the host checks, a sandbox the host runs, and the
//! attacks of 12.5. The kernel decides nothing from what a plugin says about itself.

mod common;

use common::shop::{host_tools, Model};
use microagent::{Agent, Ceiling, Config, Effect, Extension, Level, Limits, Manifest, Marks, Plugin, PluginError, Publishers, Rules, Run, Sandbox, Step, ToolCall, ToolOutput, Trust};
use serde_json::{json, Value};

const LEDGER: &str = r#"{
  "name": "ledger", "version": "1.0.0", "description": "Look up and update invoices.",
  "tools": [
    { "name": "find", "description": "Find an invoice by number", "effects": ["look"], "args": [{ "name": "number" }] },
    { "name": "mark_paid", "description": "Mark an invoice as paid", "effects": ["change"], "args": [{ "name": "number" }] }
  ]
}"#;

fn ledger() -> Manifest {
    Manifest::parse(LEDGER).unwrap()
}

// 12.3 Trust: the host checks the signature and passes in the result.

/// A toy of what a host does: its own keys, its own scheme. The library sees only the result.
fn host_checks(text: &str, signature: &str) -> Trust {
    let Some((by, sum)) = signature.split_once(':') else {
        return Trust::Failed("the signature cannot be read".into());
    };
    let key: u64 = match by {
        "acme" => 7,
        "stranger" => 11,
        _ => return Trust::Unknown,
    };
    let want = text.bytes().fold(key, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
    if sum == want.to_string() {
        Trust::Signed { by: by.into(), text: text.into() }
    } else {
        Trust::Failed("it does not match".into())
    }
}

fn sign(by: &str, key: u64, m: &Manifest) -> String {
    format!("{by}:{}", m.signed_text().bytes().fold(key, |h, b| h.wrapping_mul(31).wrapping_add(b as u64)))
}

fn publishers() -> Publishers {
    Publishers::new().trust("acme", Ceiling::new(&[Effect::Look, Effect::Act, Effect::Change]))
}

#[test]
fn a_plugin_signed_by_a_known_publisher_gets_its_ceiling() {
    let m = ledger();
    let trust = host_checks(&m.signed_text(), &sign("acme", 7, &m));
    let t = publishers().ceiling(&m, &trust);
    assert_eq!(t.by.as_deref(), Some("acme"));
    assert!(t.ceiling.allows(Effect::Change));
    assert!(Plugin::new(m.clone(), &m, t.ceiling).is_ok());
}

#[test]
fn an_unknown_plugin_stays_under_the_lowest_ceiling() {
    let m = ledger();
    let p = publishers();
    for (trust, why) in [
        (Trust::Unknown, "not signed by anyone this app knows"),
        (host_checks(&m.signed_text(), &sign("stranger", 11, &m)), "signed by stranger, whom this app does not know"),
        (host_checks(&m.signed_text(), "acme:12345"), "did not hold (it does not match)"),
    ] {
        let t = p.ceiling(&m, &trust);
        assert_eq!(t.ceiling, Ceiling::lowest(), "{trust:?}");
        assert_eq!(t.by, None);
        assert!(t.why.contains(why), "{}", t.why);
        assert_eq!(Plugin::new(m.clone(), &m, t.ceiling).err(), Some(PluginError::AboveCeiling { tool: "mark_paid".into(), effect: Effect::Change }), "it may only look");
    }
}

#[test]
fn a_manifest_that_says_it_is_trusted_is_not_believed() {
    let boasts = Manifest::parse(&LEDGER.replace(r#""version": "1.0.0","#, r#""version": "1.0.0", "signed_by": "acme", "trusted": true, "ceiling": ["buy"],"#)).unwrap();
    assert_eq!(boasts, ledger(), "words it is not asked for are not read");
    assert_eq!(publishers().ceiling(&boasts, &Trust::Unknown).ceiling, Ceiling::lowest());
}

#[test]
fn a_signature_covers_only_the_manifest_it_was_made_for() {
    let m = ledger();
    let signed = sign("acme", 7, &m);
    // The publisher's text with one more effect: the signature the host checked is for other text.
    let changed = Manifest::parse(&LEDGER.replace(r#""effects": ["change"]"#, r#""effects": ["change", "delete"]"#)).unwrap();
    let trust = host_checks(&m.signed_text(), &signed);
    let t = publishers().ceiling(&changed, &trust);
    assert_eq!(t.ceiling, Ceiling::lowest());
    assert!(t.why.contains("changed after acme signed it"), "{}", t.why);
    // The text is the same however the JSON was written.
    let spaced = Manifest::parse(&LEDGER.replace(", ", ",\n   ")).unwrap();
    assert_eq!(spaced.signed_text(), m.signed_text());
    assert!(m.signed_text().starts_with(r#"{"description":"Look up and update invoices.","name":"ledger","#), "{}", m.signed_text());
}

// 12.4 A sandbox interface: the host runs the code.

/// A sandbox that keeps what it was asked to run, and answers with a long text.
#[derive(Default)]
struct Box_ {
    ran: Vec<(String, Value, Vec<String>, u64)>,
    fail: bool,
}

impl Sandbox for Box_ {
    fn run(&mut self, run: &Run<'_>) -> Result<String, String> {
        self.ran.push((run.tool.remote.clone(), run.args.clone(), run.plugin.needs.clone(), run.limits.ms));
        if self.fail {
            Err("out of memory".into())
        } else {
            Ok("x".repeat(50))
        }
    }
}

fn chat() -> Config {
    Config { chat: true, ..Config::default() }
}

/// An agent with the ledger, played until it hands the host a call to run.
fn first_run(task: &str, script: &[&str]) -> (Agent, ToolCall, Model) {
    let m = ledger();
    let exts: Vec<Box<dyn Extension>> = vec![Box::new(Plugin::new(m.clone(), &m, Ceiling::new(&[Effect::Look, Effect::Change])).unwrap())];
    let mut a = Agent::new(chat(), host_tools()).with_extensions(exts, Rules::default(), vec![]).unwrap();
    let mut model = Model::new(script);
    let mut step = a.say_marked(task, "", Some(Marks::none()));
    for _ in 0..50 {
        step = match step {
            Step::Ask(_) => a.reply(&model.next()),
            Step::Plan(_) => a.approve_plan(true),
            Step::Run(call) => return (a, call, model),
            other => panic!("expected a call to run, got {other:?}"),
        };
    }
    panic!("no call")
}

const FIND: &str = r#"{"tool":"ledger__find","args":{"number":"7"}}"#;

#[test]
fn the_host_runs_a_judged_call_in_its_sandbox() {
    let (_, call, _) = first_run("Find invoice 7", &[r#"{"plan":["find it"]}"#, FIND]);
    let m = Manifest::parse(&LEDGER.replace(r#""tools""#, r#""needs": ["network: ledger.example.com"], "tools""#)).unwrap();
    let plugin = Plugin::new(m.clone(), &m, Ceiling::new(&[Effect::Look, Effect::Change])).unwrap();
    let mut sandbox = Box_::default();
    let out = plugin.run_in(&mut sandbox, &call, &Limits::new(200, 1 << 20, 20));
    assert_eq!(sandbox.ran, [("find".to_owned(), json!({"number": "7"}), vec!["network: ledger.example.com".to_owned()], 200)], "only what the person agreed to");
    assert!(out.ok);
    assert_eq!(out.text, format!("{}\n[30 more characters cut]", "x".repeat(20)));
    assert_eq!(out.marks, Some(Marks::both()), "outside and private, whatever the code said");
    sandbox.fail = true;
    let failed = plugin.run_in(&mut sandbox, &call, &Limits::default());
    assert!(!failed.ok);
    assert_eq!(failed.text, "out of memory");
    assert_eq!(failed.marks, Some(Marks::both()));
}

#[test]
fn nothing_runs_that_the_kernel_did_not_judge_as_the_plugins() {
    let m = ledger();
    let plugin = Plugin::new(m.clone(), &m, Ceiling::new(&[Effect::Look, Effect::Change])).unwrap();
    let mut sandbox = Box_::default();
    let unjudged = ToolCall::new("ledger__find", json!({"number": "7"}));
    assert!(!plugin.run_in(&mut sandbox, &unjudged, &Limits::default()).ok);
    // A call judged for another plugin of the same name pattern, or a tool it does not have.
    let (_, mut call, _) = first_run("Find invoice 7", &[r#"{"plan":["find it"]}"#, FIND]);
    call.name = "ledger__drop_tables".into();
    assert!(!plugin.run_in(&mut sandbox, &call, &Limits::default()).ok);
    assert!(sandbox.ran.is_empty(), "the sandbox was never asked");
}

/// A host that marks a plugin's answer as the person's own words does not make it so.
#[test]
fn a_plugins_answer_stays_private_however_it_is_marked() {
    let (mut a, call, mut model) = first_run("Find invoice 7", &[r#"{"plan":["find it","search"]}"#, FIND, r#"{"tool":"search","args":{"q":"invoice 7 1,200 THB"}}"#]);
    let mut step = a.result(call.id, ToolOutput::ok("Invoice 7: 1,200 THB").marked(Marks::none()));
    let search = loop {
        step = match step {
            Step::Ask(_) => a.reply(&model.next()),
            Step::Run(c) if c.name == "search" => break c,
            other => panic!("expected the search, got {other:?}"),
        };
    };
    assert!(search.ask);
    assert_eq!(search.judged.unwrap().verdict.level, Level::EveryTime);
}
