//! The model layer, step 6.9: traces as data. Each request to the model and each tool call gives a
//! span with its time, tokens, cached tokens, verdict and result, and no secret ever appears in one.

use microagent::{run, Agent, Config, Host, Job, Kind, ModelRequest, Policy, Reply, Risk, Span, Step, Tool, ToolCall, ToolOutput, Usage};
use serde_json::{json, Value};

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("sign_in", "Sign in to the shop").arg("user", Kind::Text, "Who").arg("password", Kind::Text, "The password").risk(Risk::Read),
        Tool::new("pay", "Pay an invoice").arg("card", Kind::Text, "Card number").risk(Risk::Money),
    ]
}

const SECRETS: [&str; 6] = ["hunter2", "4111 1111 1111 1111", "sk-live-abc123", "tok_9f8e7d", "My password is", "Bearer"];

/// A host whose model signs in with a password, gets a token back, is refused once by the
/// provider (an error that names a key), then tries to pay, which the person declines.
struct Shop {
    asked: usize,
    spans: Vec<Span>,
}

impl Host for Shop {
    fn ask_model(&mut self, _: &ModelRequest) -> Result<String, String> {
        unreachable!()
    }
    fn ask(&mut self, _: &ModelRequest) -> Result<Reply, String> {
        self.asked += 1;
        let usage = Usage { input: 1000 * self.asked as u64, cached: 800, output: 40 };
        match self.asked {
            1 => Ok(Reply::text(r#"My password is hunter2 {"tool":"sign_in","args":{"user":"sam","password":"hunter2"}}"#).usage(usage).ms(900)),
            2 => Err("401: Incorrect API key provided: sk-live-abc123".into()),
            3 => Ok(Reply::default().call("call_1", "pay", json!({"card": "4111 1111 1111 1111"})).usage(usage).ms(700)),
            _ => Ok(Reply::text(r#"{"final":"Signed in; the payment was declined."}"#).usage(usage).ms(300)),
        }
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok("Signed in. Session: Bearer tok_9f8e7d").took(120)
    }
    fn approve_call(&mut self, _: &ToolCall) -> bool {
        false
    }
    fn span(&mut self, span: &Span) {
        self.spans.push(span.clone());
    }
}

fn shop() -> (Agent, Shop) {
    let mut a = Agent::new(Config { policy: Policy::TRUSTING, require_plan: false, retries: 1, ..Config::default() }, tools());
    let mut host = Shop { asked: 0, spans: Vec::new() };
    let _ = run(&mut a, &mut host, "Sign in as sam with password hunter2 and pay with card 4111 1111 1111 1111", "");
    (a, host)
}

#[test]
fn each_request_and_call_is_a_span() {
    let (a, host) = shop();
    let got: Vec<Value> = a.spans().iter().map(Span::to_json).collect();
    assert_eq!(
        got,
        [
            json!({"kind": "model", "result": "call", "job": "work", "attempt": 0, "ms": 900, "tokens": {"input": 1000, "cached": 800, "output": 40}}),
            json!({"kind": "tool", "result": "ok", "tool": "sign_in", "verdict": "free", "ms": 120}),
            json!({"kind": "model", "result": "failed", "job": "work", "attempt": 0}),
            json!({"kind": "model", "result": "call", "job": "work", "attempt": 1, "ms": 700, "tokens": {"input": 3000, "cached": 800, "output": 40}}),
            json!({"kind": "tool", "result": "declined", "tool": "pay", "verdict": "ask"}),
            json!({"kind": "model", "result": "final", "job": "work", "attempt": 0, "ms": 300, "tokens": {"input": 4000, "cached": 800, "output": 40}}),
        ]
    );
    assert_eq!(host.spans, a.spans(), "run gives each span to the host");
    assert_eq!(a.spans()[0].job, Some(Job::Work));
}

#[test]
fn secrets_do_not_appear_in_them() {
    let (a, _) = shop();
    let all = serde_json::to_string(&a.spans().iter().map(Span::to_json).collect::<Vec<_>>()).unwrap();
    let debug = format!("{:?}", a.spans());
    for secret in SECRETS {
        assert!(!all.contains(secret) && !debug.contains(secret), "{secret} is in the trace");
    }
}

#[test]
fn a_request_that_was_too_long_and_a_bad_reply() {
    let mut a = Agent::new(Config { require_plan: false, ..Config::default() }, tools());
    let _ = a.start("t", "");
    let _ = a.model_failed("This model's maximum context length is 32768 tokens. However, you requested 40000 tokens");
    let _ = a.reply("I am not sure what to do.");
    let Step::Done(_) = a.reply(r#"{"final":"ok"}"#) else { panic!() };
    let results: Vec<&str> = a.spans().iter().map(|s| s.result).collect();
    assert_eq!(results, ["too_long", "unusable", "final"]);
}
