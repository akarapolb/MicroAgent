//! The model layer, step 6.8: the person can say something while the agent works, and the model
//! sees it at the next step.

use microagent::{run, Agent, Config, Host, Kind, ModelRequest, Policy, Risk, Specialist, Step, Tool, ToolCall, ToolOutput};
use serde_json::Value;

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
        Tool::new("save", "Save a note").arg("name", Kind::Text, "Which note").arg("text", Kind::Text, "Its text").risk(Risk::Write),
    ]
}

fn config() -> Config {
    Config { policy: Policy::TRUSTING, require_plan: false, messages: true, ..Config::default() }
}

fn ask_of(step: Step) -> ModelRequest {
    match step {
        Step::Ask(r) => r,
        other => panic!("wanted a request, got {other:?}"),
    }
}

#[test]
fn it_is_seen_at_the_next_step() {
    let mut a = Agent::new(config(), tools());
    let _ = a.start("Copy note a to b", "");
    let Step::Run(c) = a.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    // While the call runs, the person says something. The call is not stopped.
    assert!(a.steer("Copy it to note c instead"));
    let Step::Run(same) = a.resume() else { panic!("the call under way stays") };
    assert_eq!(same.id, c.id);
    let r = ask_of(a.result(c.id, ToolOutput::ok("note a says hi")));
    // After the result, in both forms.
    let result_at = r.prompt.find("Result: note a says hi").unwrap();
    let said_at = r.prompt.find("Person: Copy it to note c instead").unwrap();
    assert!(result_at < said_at);
    assert_eq!(r.messages.last().unwrap().text(), "Copy it to note c instead");
    assert!(a.trace().iter().any(|e| e.kind == "say" && e.text == "Copy it to note c instead"));
}

#[test]
fn while_the_model_is_asked_it_waits_for_the_next_request() {
    let mut a = Agent::new(config(), tools());
    let first = ask_of(a.start("Copy note a to b", ""));
    assert!(a.steer("and to c"));
    // The request already out is not changed, so the model's reply still answers it.
    assert_eq!(ask_of(a.resume()), first);
    let Step::Run(c) = a.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    let r = ask_of(a.result(c.id, ToolOutput::ok("hi")));
    assert!(r.prompt.ends_with("Person: and to c\n\nReply with the next tool call, or the final."), "{}", r.prompt);
}

#[test]
fn not_after_the_task_is_over() {
    let mut a = Agent::new(config(), tools());
    assert!(!a.steer("too early"));
    let _ = a.start("t", "");
    assert!(!a.steer("   "));
    let Step::Done(_) = a.reply(r#"{"final":"done"}"#) else { panic!() };
    assert!(!a.steer("too late"));
}

#[test]
fn a_specialist_at_work_hears_it() {
    let mut lead = Agent::new(Config { messages: false, ..config() }, tools()).with_specialists(vec![Specialist::new("reader", "Reads notes").tools(&["read"])]);
    let mut host = Steered { said: false, asked: Vec::new() };
    let o = run(&mut lead, &mut host, "Have the reader read a", "");
    assert_eq!(o.summary, "The reader read c.");
    // The specialist's second request has the person's words.
    assert!(host.asked[2].prompt.contains("Person: Read note c, not a"), "{}", host.asked[2].prompt);
}

/// A host whose person speaks up while the specialist's first call runs.
struct Steered {
    said: bool,
    asked: Vec<ModelRequest>,
}

impl Host for Steered {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        self.asked.push(req.clone());
        Ok(match self.asked.len() {
            1 => r#"{"tool":"delegate","args":{"to":"reader","task":"read a"}}"#,
            2 => r#"{"tool":"read","args":{"name":"a"}}"#,
            3 => r#"{"tool":"read","args":{"name":"c"}}"#,
            4 => r#"{"final":"c says hi"}"#,
            _ => r#"{"final":"The reader read c."}"#,
        }
        .into())
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok("a note")
    }
    fn news(&mut self) -> Vec<String> {
        // Once the specialist has made its first call.
        if self.asked.len() == 2 && !self.said {
            self.said = true;
            return vec!["Read note c, not a".into()];
        }
        Vec::new()
    }
}

#[test]
fn it_survives_a_snapshot() {
    let mut a = Agent::new(config(), tools());
    let _ = a.start("Copy note a to b", "");
    let Step::Run(c) = a.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    a.steer("Use c");
    let mut b = Agent::restore(config(), tools(), &a.snapshot()).unwrap();
    let r = ask_of(b.result(c.id, ToolOutput::ok("hi")));
    assert!(r.prompt.contains("Person: Use c"));
}

#[test]
fn the_json_form_takes_it_and_keeps_the_step() {
    let mut a = Agent::new(config(), tools());
    let _ = a.start("Copy note a to b", "");
    let Step::Run(c) = a.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    let step = a.apply_json(r#"{"do":"steer","text":"Use c"}"#).unwrap();
    let v: Value = serde_json::from_str(&a.step_json(&step)).unwrap();
    assert_eq!((v["step"].as_str(), v["id"].as_u64()), (Some("run"), Some(c.id as u64)));
}
