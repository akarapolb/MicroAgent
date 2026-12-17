//! The model layer, step 6.3: how tools are shown and replies read is a part that can be swapped.
//! Every scene here runs twice, once with the text form and once with the native form, and both
//! must end the same way, with the same calls.

use microagent::{run, say, Agent, Config, Event, Host, Kind, ModelRequest, NativeProtocol, Outcome, Policy, Reply, Risk, Specialist, Step, Stop, TextProtocol, Tool, ToolCall, ToolOutput, PROPOSE_PLAN};
use serde_json::{json, Value};

/// What the model says, in neither form.
#[derive(Clone)]
enum Say {
    Plan(&'static [&'static str]),
    Call(&'static str, Value),
    Calls(Vec<(&'static str, Value)>),
    Final(&'static str),
}

fn text_form(s: &Say) -> Reply {
    Reply::text(&match s {
        Say::Plan(steps) => json!({ "plan": steps }).to_string(),
        Say::Call(n, a) => json!({"tool": n, "args": a}).to_string(),
        Say::Calls(list) => json!({"tools": list.iter().map(|(n, a)| json!({"tool": n, "args": a})).collect::<Vec<_>>()}).to_string(),
        Say::Final(t) => json!({ "final": t }).to_string(),
    })
}

fn native_form(s: &Say) -> Reply {
    match s {
        Say::Plan(steps) => Reply::default().call("", PROPOSE_PLAN, json!({ "steps": steps })),
        Say::Call(n, a) => Reply::default().call("", n, a.clone()),
        Say::Calls(list) => list.iter().fold(Reply::default(), |r, (n, a)| r.call("", n, a.clone())),
        Say::Final(t) => Reply::text(t),
    }
}

struct Scripted {
    native: bool,
    script: Vec<Say>,
    at: usize,
    calls: Vec<(String, Value)>,
    events: Vec<String>,
    asked: Vec<ModelRequest>,
}

impl Host for Scripted {
    fn ask_model(&mut self, _: &ModelRequest) -> Result<String, String> {
        Err("this host answers with ask".into())
    }
    fn ask(&mut self, req: &ModelRequest) -> Result<Reply, String> {
        self.asked.push(req.clone());
        let s = self.script.get(self.at).cloned().ok_or("the script ran out")?;
        self.at += 1;
        Ok(if self.native { native_form(&s) } else { text_form(&s) })
    }
    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
        self.calls.push((call.name.clone(), call.args.clone()));
        ToolOutput::ok(format!("{} done", call.name))
    }
    fn ask_person(&mut self, _q: &str) -> Option<String> {
        Some("blue".into())
    }
    fn event(&mut self, e: &Event) {
        self.events.push(format!("{}: {}", e.kind, e.text));
    }
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
        Tool::new("save", "Save a note").arg("name", Kind::Text, "Which note").arg("text", Kind::Text, "Its text").risk(Risk::Write),
    ]
}

/// What a run left: its outcome, the calls the host ran and the trace, with the native form's own
/// words for a bad reply made the same as the text form's.
type Ran = (Outcome, Vec<(String, Value)>, Vec<String>, Vec<ModelRequest>);

fn scene(native: bool, cfg: Config, script: &[Say], build: impl Fn(Agent) -> Agent, task: &str) -> Ran {
    let mut agent = build(Agent::new(cfg, tools()));
    if native {
        agent = agent.with_protocol(NativeProtocol);
    } else {
        agent = agent.with_protocol(TextProtocol);
    }
    let mut host = Scripted { native, script: script.to_vec(), at: 0, calls: Vec::new(), events: Vec::new(), asked: Vec::new() };
    let out = run(&mut agent, &mut host, task, "");
    assert_eq!(host.at, script.len(), "the whole script was used");
    (out, host.calls, host.events, host.asked)
}

fn both(cfg: Config, script: &[Say], build: impl Fn(Agent) -> Agent + Copy, task: &str) -> Ran {
    let text = scene(false, cfg.clone(), script, build, task);
    let native = scene(true, cfg, script, build, task);
    assert_eq!(text.0, native.0, "the same outcome");
    assert_eq!(text.1, native.1, "the same calls");
    assert_eq!(text.2, native.2, "the same trace");
    native
}

fn trusting() -> Config {
    Config { policy: Policy::TRUSTING, ..Config::default() }
}

#[test]
fn a_plan_then_calls_then_the_end() {
    let (out, calls, events, _) = both(
        trusting(),
        &[Say::Plan(&["read a", "save a"]), Say::Call("read", json!({"name": "a"})), Say::Call("save", json!({"name": "a", "text": "hi"})), Say::Final("Read and saved a.")],
        |a| a,
        "Copy note a",
    );
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.summary, "Read and saved a.");
    assert_eq!(calls.len(), 2);
    assert_eq!(events[0], "plan: read a | save a");
}

#[test]
fn a_batch_of_calls() {
    let (out, calls, ..) = both(
        Config { require_plan: false, max_batch: 2, ..trusting() },
        &[Say::Calls(vec![("read", json!({"name": "a"})), ("read", json!({"name": "b"}))]), Say::Final("Both read.")],
        |a| a,
        "Read a and b",
    );
    assert_eq!((out.stop, calls.len()), (Stop::Done, 2));
}

#[test]
fn a_call_before_the_plan_is_sent_back() {
    let (out, _, events, _) = both(trusting(), &[Say::Call("save", json!({"name": "a", "text": "x"})), Say::Plan(&["save a"]), Say::Call("save", json!({"name": "a", "text": "x"})), Say::Final("Saved.")], |a| a, "Save a");
    assert_eq!(out.stop, Stop::Done);
    assert!(events.contains(&"retry: make a plan first".to_owned()));
}

#[test]
fn an_unknown_tool_and_bad_arguments_are_sent_back() {
    let (out, _, events, asked) = both(
        Config { require_plan: false, ..trusting() },
        &[Say::Call("delete_all", json!({})), Say::Call("read", json!({"nom": "a"})), Say::Call("read", json!({"name": "a"})), Say::Final("Read.")],
        |a| a,
        "Read a",
    );
    assert_eq!(out.stop, Stop::Done);
    assert!(events.iter().any(|e| e.starts_with("retry: there is no tool called delete_all")));
    assert_eq!(events.iter().filter(|e| e.starts_with("retry:")).count(), 2);
    // Each form tells the model how to try again in its own words.
    assert!(asked[1].messages.last().unwrap().text().ends_with("Call a tool, or reply in words when you are done."));
}

#[test]
fn the_call_limit() {
    let (out, calls, ..) = both(
        Config { require_plan: false, max_calls: 1, ..trusting() },
        &[Say::Call("read", json!({"name": "a"})), Say::Call("read", json!({"name": "b"}))],
        |a| a,
        "Read a and b",
    );
    assert_eq!((out.stop, calls.len()), (Stop::CallLimit, 1));
}

#[test]
fn a_question_for_the_person() {
    let (out, ..) = both(
        Config { require_plan: false, ..trusting() },
        &[Say::Call("ask_user", json!({"question": "Which colour?"})), Say::Final("Blue it is.")],
        |a| a.with_questions(),
        "Pick a colour",
    );
    assert_eq!(out.summary, "Blue it is.");
}

#[test]
fn a_specialist_uses_the_same_form() {
    let (out, calls, ..) = both(
        Config { require_plan: false, ..trusting() },
        &[Say::Call("delegate", json!({"to": "reader", "task": "read a"})), Say::Call("read", json!({"name": "a"})), Say::Final("a says hi"), Say::Final("The reader read a.")],
        |a| a.with_specialists(vec![Specialist::new("reader", "Reads notes").tools(&["read"])]),
        "Have a specialist read a",
    );
    assert_eq!((out.stop, out.summary.as_str(), calls.len()), (Stop::Done, "The reader read a.", 1));
}

#[test]
fn a_conversation_goes_on_in_both_forms() {
    for native in [false, true] {
        let mut agent = Agent::new(Config { chat: true, require_plan: false, ..trusting() }, tools());
        if native {
            agent = agent.with_protocol(NativeProtocol);
        }
        let script = vec![Say::Call("read", json!({"name": "a"})), Say::Final("It says hi."), Say::Final("You're welcome.")];
        let mut host = Scripted { native, script, at: 0, calls: Vec::new(), events: Vec::new(), asked: Vec::new() };
        assert_eq!(run(&mut agent, &mut host, "What does a say?", "").summary, "It says hi.");
        assert_eq!(say(&mut agent, &mut host, "Thanks", "").summary, "You're welcome.");
        // The first part of the conversation is still there, in the form it was said in.
        let last = host.asked.last().unwrap();
        if native {
            assert!(last.messages.iter().any(|m| m.text() == "It says hi."));
        } else {
            assert!(last.prompt.contains(r#"You: {"final":"It says hi."}"#), "{}", last.prompt);
        }
    }
}

#[test]
fn native_tools_go_to_the_provider_and_not_into_the_instructions() {
    let (_, _, _, asked) = both(trusting(), &[Say::Plan(&["read a"]), Say::Call("read", json!({"name": "a"})), Say::Final("Read.")], |a| a, "Read a");
    let first = &asked[0];
    let names: Vec<&str> = first.tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["read", "save", PROPOSE_PLAN]);
    assert_eq!(first.tools[0]["parameters"]["required"], json!(["name"]));
    assert!(!first.system.contains(r#"{"tool":"#), "{}", first.system);
    assert!(first.system.contains("First call propose_plan"));
    // The tools stay the same after the plan, so the cached beginning does too.
    assert_eq!(asked[1].tools, first.tools);
    assert_eq!(asked[1].messages[0], first.messages[0]);

    let (_, _, _, asked) = scene(false, trusting(), &[Say::Plan(&["read a"]), Say::Call("read", json!({"name": "a"})), Say::Final("Read.")], |a| a, "Read a");
    assert!(asked[0].tools.is_empty() && asked[0].messages.is_empty(), "the text form asks for neither");
}

#[test]
fn a_native_model_that_writes_the_text_form_is_understood() {
    let mut agent = Agent::new(Config { require_plan: false, ..trusting() }, tools()).with_protocol(NativeProtocol);
    let _ = agent.start("Read a", "");
    let Step::Run(c) = agent.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    let _ = agent.result(c.id, ToolOutput::ok("hi"));
    let Step::Done(o) = agent.reply("<think>done</think>Note a says hi.") else { panic!() };
    assert_eq!(o.summary, "Note a says hi.");
    assert_eq!(o.data, json!({"final": "Note a says hi."}));
}
