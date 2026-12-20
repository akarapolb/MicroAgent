//! Part 17: what 1.0 promises (`docs/promises.md`), one test for each promise.
//!
//! The files in `tests/promises/` were written by 0.6.0 and are never changed: a later version must
//! still read every one of them. To add files for a new version, run
//! `cargo test --test promises -- --ignored write_this_versions_files` and commit the new ones
//! beside the old.

// The API test spells out the exact type of each method on purpose.
#![allow(clippy::type_complexity)]

mod common;

use std::path::PathBuf;

use common::shop::{go, host_tools, Browser, Model, Shop};
use serde_json::{json, Value};

// Promise 1: the code API. Every name below is part of 1.0; removing or renaming one breaks this file.
#[allow(unused_imports)]
use microagent::{
    error_json, estimate_tokens, newest_that_fit, normalize_address, run, say, site_of, too_long, Agent, AgentError, AgentId, Answer, Approval, Arg, Attachment, Block, Call, Ceiling,
    CheckedStream, Chunks, Config, Context, Effect, Ended, Event, Extension, Fact, FinalStream, Form, Grant, HandOver, History, Host, Improvement, Improvements, Info, Input, Inspect,
    Job, Judged, Judgement, Kind, Level, Limits, Manifest, ManifestError, Marks, Message, ModelRequest, Move, NativeProtocol, Note, Notebook, Origin, Outcome, Param, Part, PlanPlace,
    Plugin, PluginArg, PluginError, PluginTool, Policy, Price, Private, Proposed, Protocol, Publishers, Ready, Recipe, Reopen, Reply, ReplyCheck, Review, Risk, Role, Rules, Run,
    Sandbox, Sends, Skill, Source, Span, Specialist, Step, Stop, Team, TextProtocol, Tool, ToolCall, ToolOutput, Toolbox, Trigger, Trust, Trusted, Usage, Veil, Verdict, Window,
    ASK_USER, DELEGATE, FIND_TOOL, HELPER, IMPROVEMENT_PREFIX, MAX_FOUND, MAX_IMPROVEMENT_CHARS, MAX_PLAN_PLACES, MAX_PLUGIN_NAME, MAX_SKILL_CHARS, PLUGIN_PREFIX, PROPOSE_PLAN,
    REMEMBER, USE_SKILL, WIRE,
};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("promises")
}

fn file(name: &str) -> String {
    std::fs::read_to_string(dir().join(name)).unwrap_or_else(|e| panic!("tests/promises/{name}: {e}"))
}

#[test]
fn the_code_api_keeps_its_ways_in() {
    // The main methods keep their shape.
    let _: fn(Config, Vec<Tool>) -> Agent = Agent::new;
    let _: fn(&mut Agent, &str, &str) -> Step = Agent::start;
    let _: fn(&mut Agent, Input) -> Step = Agent::begin;
    let _: fn(&mut Agent, &str) -> Step = Agent::reply;
    let _: fn(&mut Agent, bool) -> Step = Agent::approve_plan;
    let _: fn(&mut Agent, u32, ToolOutput) -> Step = Agent::result;
    let _: fn(&mut Agent, &str) -> Step = Agent::answer;
    let _: fn(&mut Agent, &str, &str) -> Step = Agent::say;
    let _: fn(&mut Agent) -> Step = Agent::stop;
    let _: fn(&mut Agent) -> Step = Agent::resume;
    let _: fn(&mut Agent, u32, Result<Value, String>) -> Result<Step, AgentError> = Agent::facts;
    let _: fn(&mut Agent, u32, Answer) -> Result<Step, AgentError> = Agent::decide;
    let _: fn(&mut Agent, u32, Ended) -> Result<Step, AgentError> = Agent::handed;
    let _: fn(&mut Agent, u32) -> Result<Step, AgentError> = Agent::changed;
    let _: fn(&mut Agent, u32, Ended) -> Result<Step, AgentError> = Agent::settle;
    let _: fn(&mut Agent, &Grant) = Agent::revoke;
    let _: fn(&Agent) -> String = Agent::snapshot;
    let _: fn(Config, Vec<Tool>, &str) -> Result<Agent, String> = Agent::restore;
    let _: fn(Config, Vec<Tool>, &str, Reopen) -> Result<Agent, AgentError> = Agent::open;
    let _: fn(&Agent, &Step) -> String = Agent::step_json;
    let _: fn(&mut Agent, &str) -> Result<Step, AgentError> = Agent::apply_json;
    let _: fn(&Agent) -> String = Agent::grants_json;
    let _: fn(&mut Agent, &str) -> Result<(), AgentError> = Agent::revoke_json;
    let _: fn(Agent, Vec<Box<dyn Extension>>, Rules, Vec<Grant>) -> Result<Agent, AgentError> = Agent::with_extensions;
    // The old ways to memory, skills and specialists stay beside the extensions they became.
    let _: fn(Agent, Vec<String>) -> Agent = Agent::with_memory;
    let _: fn(Agent, Vec<Skill>) -> Agent = Agent::with_skills;
    let _: fn(Agent, Vec<Specialist>) -> Agent = Agent::with_specialists;
    let _: fn(Agent) -> Agent = Agent::with_questions;
    let _: fn(&Agent) -> &[String] = Agent::memory;
    let _: fn(&Agent) -> &[String] = Agent::new_notes;
    let _: fn(&Agent, &ToolCall) -> Result<(Agent, Step), String> = Agent::start_child;
    let _: fn(&Recipe, &[(&str, &str)]) -> Result<String, String> = Recipe::fill;
    let _: fn(&AgentError) -> String = error_json;
    // The names the model sees for the agent's own tools.
    assert_eq!([DELEGATE, HELPER, REMEMBER, USE_SKILL, ASK_USER, FIND_TOOL], ["delegate", "helper", "remember", "use_skill", "ask_user", "find_tool"]);
    // The agent stays Send and Sync.
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Agent>();
}

/// An extension that gives only its name still compiles and is as careful as it can be: every other
/// method has a default, and a new one will too.
#[test]
fn an_extension_needs_only_its_name() {
    struct Bare;
    impl Extension for Bare {
        fn info(&self) -> Info {
            Info::new("bare", "1.0.0")
        }
    }
    let b = Bare;
    assert!(b.tools().is_empty() && b.guidance().is_empty() && b.save().is_null());
    let a = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(Bare)], Rules::default(), vec![]);
    assert!(a.is_ok());
}

/// Promise 2: snapshots. Every snapshot an earlier version wrote still opens.
#[test]
fn a_version_1_snapshot_still_restores() {
    let mut a = Agent::restore(Config::default(), host_tools(), include_str!("snapshots/v1.json")).expect("version 1 restores");
    assert!(matches!(a.resume(), Step::Ask(_)));
}

fn plain_tools() -> Vec<Tool> {
    vec![Tool::new("lookup", "Look something up").arg("q", Kind::Text, "What to find").risk(Risk::Read)]
}

fn crisp() -> Skill {
    Skill::new("crisp-writing", "Use when writing for executives.", "Short sentences.")
}

fn plain_agent() -> Agent {
    Agent::new(Config::default(), plain_tools()).with_memory(vec!["The person likes tea.".into()]).with_skills(vec![crisp()]).with_questions()
}

/// A 0.6.0 task without extensions, saved while a call waits to run, after a skill was loaded and
/// a note kept.
fn plain_snapshot() -> String {
    let mut a = plain_agent();
    a.start("Find the tea shop", "");
    a.reply(r#"{"plan":["look it up"]}"#);
    a.approve_plan(true);
    a.reply(r#"{"tool":"use_skill","args":{"name":"crisp-writing"}}"#);
    a.reply(r#"{"tool":"remember","args":{"note":"The person's shop is on Silom."}}"#);
    let step = a.reply(r#"{"tool":"lookup","args":{"q":"tea shop Silom"}}"#);
    assert!(matches!(step, Step::Run(_)), "{step:?}");
    a.snapshot()
}

#[test]
fn a_version_2_snapshot_without_extensions_still_restores() {
    let text = file("snapshot-0.6.0-plain.json");
    let mut a = Agent::restore(Config::default(), plain_tools(), &text).expect("restores").with_memory(vec!["The person likes tea.".into()]).with_skills(vec![crisp()]).with_questions();
    let call = match a.resume() {
        Step::Run(c) => c,
        other => panic!("the waiting call comes back: {other:?}"),
    };
    assert_eq!((call.name.as_str(), call.args["q"].as_str()), ("lookup", Some("tea shop Silom")));
    assert_eq!(a.new_notes(), ["The person's shop is on Silom."]);
    let Step::Ask(req) = a.result(call.id, ToolOutput::ok("Silom Tea, 12 Silom Road")) else { panic!("the model is asked next") };
    assert!(req.prompt.contains("Skill crisp-writing:"), "the loaded skill stays loaded");
    let Step::Ask(again) = a.reply(r#"{"tool":"use_skill","args":{"name":"crisp-writing"}}"#) else { panic!() };
    assert!(again.prompt.contains("already loaded"));
    // The new way opens it too.
    assert!(Agent::open(Config::default(), plain_tools(), &text, Reopen::new(vec![])).is_ok());
}

const TASK: &str = "Pay for my cart at https://shop.test/cart";

fn reopen() -> Reopen {
    Reopen::new(vec![Box::new(Browser::new())]).sealed(true)
}

/// A 0.6.0 task with the browser, saved while the order waits for the person's yes.
fn order_snapshot() -> String {
    let mut model = Model::new(&[r#"{"plan":["open the cart","pay"]}"#, r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#, r#"{"tool":"browser_click","args":{"ref":"e5"}}"#]);
    let mut shop = Shop::new();
    let mut a = Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap();
    let first = a.start(TASK, "");
    let q = match go(&mut a, first, &mut shop, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    let step = a.decide(q.id, Answer::Task).unwrap();
    let step = go(&mut a, step, &mut shop, &mut model);
    assert!(matches!(&step, Step::Approve(o) if o.judged.judgement.effects == vec![Effect::Buy]), "{step:?}");
    a.snapshot()
}

#[test]
fn a_version_2_snapshot_with_extensions_still_opens_and_never_buys_without_a_yes() {
    let text = file("snapshot-0.6.0-order.json");
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((v["v"].as_u64(), v["needs"].clone()), (Some(2), json!(["extensions"])));
    let mut a = Agent::open(Config::default(), host_tools(), &text, reopen()).expect("opens");
    match a.resume() {
        Step::Approve(q) => assert_eq!(q.judged.judgement.effects, vec![Effect::Buy]),
        other => panic!("the order is asked about again, never run: {other:?}"),
    }
    assert!(Agent::restore(Config::default(), host_tools(), &text).is_err(), "the old way still refuses a task with extensions");
}

/// Promise 3: the JSON wire format. `WIRE` is 1, and every message 0.6.0 sent is still sent with
/// the same fields and values; only new fields may be added. The words for the model are not part
/// of the promise, only that they are there.
#[test]
fn wire_is_unchanged() {
    assert_eq!(WIRE, 1);
    let transcript = file("wire-0.6.0.jsonl");
    let mut a = Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap();
    let mut lines = 0;
    for line in transcript.lines().filter(|l| !l.trim().is_empty()) {
        let rec: Value = serde_json::from_str(line).unwrap();
        let out = match a.apply_json(&rec["in"].to_string()) {
            Ok(step) => a.step_json(&step),
            Err(e) => error_json(&e),
        };
        let now: Value = serde_json::from_str(&out).unwrap();
        same_or_more(&rec["out"], &now, &format!("line {}", lines + 1));
        lines += 1;
    }
    assert!(lines > 10, "the transcript covers a whole purchase");
}

/// Every field of `then` is in `now` with the same value; words for the model need only be there.
fn same_or_more(then: &Value, now: &Value, at: &str) {
    match (then, now) {
        (Value::Object(t), Value::Object(n)) => {
            for (k, tv) in t {
                let nv = n.get(k).unwrap_or_else(|| panic!("{at}: {k} is gone"));
                if ["system", "prompt", "messages", "tools"].contains(&k.as_str()) {
                    assert_eq!(std::mem::discriminant(tv), std::mem::discriminant(nv), "{at}: {k} changed its type");
                } else {
                    same_or_more(tv, nv, &format!("{at}.{k}"));
                }
            }
        }
        (Value::Array(t), Value::Array(n)) => {
            assert_eq!(t.len(), n.len(), "{at}: a list changed its length");
            for (i, (tv, nv)) in t.iter().zip(n).enumerate() {
                same_or_more(tv, nv, &format!("{at}[{i}]"));
            }
        }
        _ => assert_eq!(then, now, "{at}"),
    }
}

/// The purchase from `tests/wire.rs`, recorded: each answer in, each step out.
fn wire_transcript() -> String {
    let mut model = Model::new(&[
        r#"{"plan":["pay"]}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/cart"}}"#,
        r#"{"tool":"browser_type","args":{"ref":"e4","text":"4111"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
        r#"{"final":"Paid."}"#,
    ]);
    let mut shop = Shop::new();
    let mut a = Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap();
    let mut out = String::new();
    let mut answer = json!({"do": "begin", "task": "Pay at https://shop.test/cart", "context": ""});
    let mut asked = 0;
    for _ in 0..100 {
        let step = a.apply_json(&answer.to_string()).expect("a right answer");
        let msg: Value = serde_json::from_str(&a.step_json(&step)).unwrap();
        out.push_str(&json!({"in": answer, "out": msg}).to_string());
        out.push('\n');
        answer = match msg["step"].as_str().unwrap() {
            "ask" => json!({"do": "reply", "text": model.next()}),
            "plan" => json!({"do": "approve_plan", "yes": true}),
            "inspect" => json!({"do": "facts", "id": msg["id"], "facts": shop.inspect(&msg["args"]).unwrap()}),
            "run" => {
                let mut call = ToolCall::new(msg["tool"].as_str().unwrap(), msg["args"].clone());
                call.id = msg["id"].as_u64().unwrap() as u32;
                let o = shop.run(&call);
                json!({"do": "result", "id": msg["id"], "ok": o.ok, "text": o.text, "addresses": o.addresses})
            }
            "approve" => {
                asked += 1;
                json!({"do": "decide", "id": msg["id"], "answer": if asked == 1 { "task" } else { "once" }})
            }
            "hand_over" => json!({"do": "handed", "id": msg["id"], "ended": "done"}),
            "done" => break,
            other => panic!("{other}"),
        };
    }
    // A wrong answer, and its error.
    out.push_str(&json!({"in": {"do": "teleport"}, "out": serde_json::from_str::<Value>(&error_json(&a.apply_json(r#"{"do":"teleport"}"#).unwrap_err())).unwrap()}).to_string());
    out.push('\n');
    out
}

/// Promise 4: manifests and the other files a host stores. Each still reads, and a plugin's signed
/// text is the same, so a signature made today still covers it.
#[test]
fn a_plugin_manifest_still_reads_and_its_signed_text_is_unchanged() {
    let m = Manifest::parse(&file("manifest-0.6.0.json")).expect("the manifest reads");
    assert_eq!(m.signed_text(), file("manifest-0.6.0.signed.txt"));
    let again = Manifest::from_json(&m.to_json()).unwrap();
    assert_eq!(again.signed_text(), m.signed_text());
}

#[test]
fn an_mcp_server_still_becomes_the_same_manifest() {
    let pages: Value = serde_json::from_str(&file("mcp-0.6.0.json")).unwrap();
    let m = microagent::mcp::manifest("tickets", &pages["initialize"], pages["tools_list"].as_array().unwrap()).expect("reads");
    assert_eq!(m.signed_text(), file("mcp-0.6.0.signed.txt"));
}

#[test]
fn an_improvement_and_a_notebook_still_read() {
    let i = Improvement::parse(&file("improvement-0.6.0.json")).expect("reads");
    assert_eq!(i.to_json(), serde_json::from_str::<Value>(&file("improvement-0.6.0.json")).unwrap());
    let nb = Notebook::from_json(&serde_json::from_str(&file("notebook-0.6.0.json")).unwrap()).expect("reads");
    assert_eq!(nb.to_json(), serde_json::from_str::<Value>(&file("notebook-0.6.0.json")).unwrap());
}

#[test]
fn a_recipe_and_a_skill_still_read() {
    let r = Recipe::from_json(&file("recipe-0.6.0.json")).expect("reads");
    assert_eq!(r.fill(&[("month", "September"), ("limit", "50,000")]).unwrap(), "Summarise spending for September and flag anything over 50,000");
    assert_eq!(r.tools, ["lookup"]);
    let s = Skill::parse(&file("SKILL-0.6.0.md")).expect("reads");
    assert_eq!((s.name.as_str(), s.body.as_str()), ("crisp-writing", "Short sentences. One idea each."));
}

fn mcp_pages() -> Value {
    json!({
        "initialize": {"serverInfo": {"name": "tickets", "version": "2.1.0"}, "instructions": "A ticket desk."},
        "tools_list": [{"tools": [
            {"name": "list_tickets", "description": "List open tickets", "inputSchema": {"type": "object", "properties": {"queue": {"type": "string", "description": "The queue"}}, "required": ["queue"]}, "annotations": {"readOnlyHint": true}},
            {"name": "close_ticket", "description": "Close a ticket", "inputSchema": {"type": "object", "properties": {"id": {"type": "integer"}}}, "annotations": {"destructiveHint": true}}
        ]}]
    })
}

/// Writes this version's files. Run by hand once per version; never overwrites a file.
#[test]
#[ignore]
fn write_this_versions_files() {
    let v = env!("CARGO_PKG_VERSION");
    let manifest = r#"{
  "name": "ledger",
  "version": "1.0.0",
  "description": "Look up invoices in the company ledger.",
  "needs": ["network: ledger.example.com"],
  "tools": [
    { "name": "find", "description": "Find an invoice by number", "effects": ["look"],
      "args": [{ "name": "number", "kind": "text", "description": "The invoice number" }] },
    { "name": "mark_paid", "description": "Mark an invoice as paid", "effects": ["change"], "place": "https://ledger.example.com",
      "args": [{ "name": "number", "kind": "text" }] }
  ],
  "skills": [{ "name": "month-end", "description": "Use at month end.", "body": "Find every open invoice first." }]
}
"#;
    let m = Manifest::parse(manifest).unwrap();
    let mcp = microagent::mcp::manifest("tickets", &mcp_pages()["initialize"], mcp_pages()["tools_list"].as_array().unwrap()).unwrap();
    let improvement = Improvement::new("bullets", "1.0.0", "Lists the person can read", "When asked for bullets, put each bullet on its own line.");
    let mut notebook = Notebook::new();
    notebook.keep(Note::by_person("asked for bullets", "Put each bullet on its own line.", "run-2026-12-18")).unwrap();
    notebook.keep(Note::from_run("a page says the price", "Check the total before paying.", "run-2026-12-19", &Marks::outside()).agreed()).unwrap();
    let notebook = notebook.to_json();
    let recipe = Recipe::new("monthly", "Summarise spending for {month} and flag anything over {limit}").param("month", "Which month").param("limit", "The spending limit").only_tools(&["lookup"]);
    let files: Vec<(String, String)> = vec![
        (format!("snapshot-{v}-plain.json"), plain_snapshot()),
        (format!("snapshot-{v}-order.json"), order_snapshot()),
        (format!("wire-{v}.jsonl"), wire_transcript()),
        (format!("manifest-{v}.json"), manifest.to_owned()),
        (format!("manifest-{v}.signed.txt"), m.signed_text()),
        (format!("mcp-{v}.json"), serde_json::to_string_pretty(&mcp_pages()).unwrap() + "\n"),
        (format!("mcp-{v}.signed.txt"), mcp.signed_text()),
        (format!("improvement-{v}.json"), improvement.to_json().to_string()),
        (format!("notebook-{v}.json"), notebook.to_string()),
        (format!("recipe-{v}.json"), recipe.to_json()),
        (format!("SKILL-{v}.md"), Skill::new("crisp-writing", "Use when writing for executives.", "Short sentences. One idea each.").to_text()),
    ];
    std::fs::create_dir_all(dir()).unwrap();
    for (name, text) in files {
        let path = dir().join(&name);
        if !path.exists() {
            std::fs::write(path, text).unwrap();
        }
    }
}
