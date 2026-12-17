//! The model layer, step 6.4: what is kept and cut is a part that can be swapped, cuts are rare and
//! large, and a request the model refuses as too long is asked again, once, with less.
//!
//! The Center trial found it: on Thai Wikipedia the page text pushed a request past qwen's 32,768
//! tokens and the task failed with "maximum context length". The error here is that reply, as vLLM
//! sends it (tests/fixtures/replies/vllm_context_overflow.json).

use microagent::{run, Agent, Config, Event, History, Host, Kind, ModelRequest, NativeProtocol, Policy, Reply, Risk, Step, Stop, Tool, ToolCall, ToolOutput, Window};
use serde_json::{json, Value};

fn overflow() -> String {
    let path = format!("{}/tests/fixtures/replies/vllm_context_overflow.json", env!("CARGO_MANIFEST_DIR"));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    v["message"].as_str().unwrap().to_owned()
}

/// A long Thai page, as browser_read gives it: about 150,000 characters.
fn thai_page() -> String {
    "ประเทศไทยมีประชากรประมาณหกสิบหกล้านคน กรุงเทพมหานครเป็นเมืองหลวง ".repeat(2300)
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("browser_read", "Read the page").arg("url", Kind::Text, "Which page").risk(Risk::Read),
        Tool::new("note", "Keep a note").arg("text", Kind::Text, "The note").risk(Risk::Read),
    ]
}

fn center() -> Config {
    Config { policy: Policy::TRUSTING, require_plan: false, history_chars: 60_000, ..Config::default() }
}

fn ask_of(step: Step) -> ModelRequest {
    match step {
        Step::Ask(r) => r,
        other => panic!("wanted a request, got {other:?}"),
    }
}

fn read_page(a: &mut Agent) -> ModelRequest {
    let _ = a.start("What is the capital of Thailand? Read th.wikipedia.org/wiki/ประเทศไทย", "");
    let Step::Run(c) = a.reply(r#"{"tool":"browser_read","args":{"url":"https://th.wikipedia.org/wiki/ประเทศไทย"}}"#) else { panic!() };
    ask_of(a.result(c.id, ToolOutput::ok(thai_page())))
}

fn size(r: &ModelRequest) -> usize {
    r.system.len() + r.prompt.len()
}

#[test]
fn a_request_too_long_for_the_model_is_asked_again_with_less() {
    let mut a = Agent::new(center(), tools());
    let first = read_page(&mut a);
    let second = ask_of(a.model_failed(&overflow()));
    // vLLM said 41,234 tokens for a limit of 32,768: what is sent shrinks by more than that.
    assert!((size(&second) as f64) < size(&first) as f64 * (32768.0 - 800.0) / 41234.0, "{} then {}", size(&first), size(&second));
    assert!(second.prompt.contains("(cut here: the other"), "the page is cut, and the model is told");
    assert!(second.prompt.contains("ประเทศไทยมีประชากร"), "the start of the page is still there");
    assert!(a.trace().iter().any(|e| e.kind == "retry" && e.text.contains("too long")));
    let Step::Done(o) = a.reply(r#"{"final":"Bangkok."}"#) else { panic!() };
    assert_eq!((o.stop, o.summary.as_str()), (Stop::Done, "Bangkok."));
}

#[test]
fn it_is_asked_again_once_only() {
    let mut a = Agent::new(center(), tools());
    let _ = read_page(&mut a);
    let _ = ask_of(a.model_failed(&overflow()));
    let Step::Done(o) = a.model_failed(&overflow()) else { panic!("a second refusal ends the task") };
    assert!(matches!(o.stop, Stop::Failed(ref why) if why.contains("maximum context length")));
}

#[test]
fn a_later_step_that_is_too_long_gets_its_own_try() {
    let mut a = Agent::new(center(), tools());
    let _ = read_page(&mut a);
    let _ = ask_of(a.model_failed(&overflow()));
    let Step::Run(c) = a.reply(r#"{"tool":"browser_read","args":{"url":"https://th.wikipedia.org/wiki/กรุงเทพมหานคร"}}"#) else { panic!() };
    let _ = ask_of(a.result(c.id, ToolOutput::ok(thai_page())));
    let _ = ask_of(a.model_failed(&overflow()));
}

#[test]
fn other_errors_still_end_the_task() {
    let mut a = Agent::new(center(), tools());
    let _ = read_page(&mut a);
    let Step::Done(o) = a.model_failed("401 Unauthorized: invalid api key") else { panic!() };
    assert!(matches!(o.stop, Stop::Failed(_)));
    // And fail() ends the task as it always did, even for an overflow.
    let mut b = Agent::new(center(), tools());
    let _ = read_page(&mut b);
    assert!(matches!(b.fail(&overflow()), Step::Done(_)));
}

/// A host whose model refuses the first request that holds the whole page.
struct Qwen {
    asked: Vec<ModelRequest>,
    refused: bool,
}

impl Host for Qwen {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        self.asked.push(req.clone());
        match self.asked.len() {
            1 => Ok(r#"{"tool":"browser_read","args":{"url":"https://th.wikipedia.org/wiki/ประเทศไทย"}}"#.into()),
            2 if !self.refused => {
                self.refused = true;
                Err(overflow())
            }
            _ => Ok(r#"{"final":"Bangkok is the capital."}"#.into()),
        }
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok(thai_page())
    }
}

#[test]
fn run_shrinks_and_asks_again_by_itself() {
    let mut a = Agent::new(center(), tools());
    let mut host = Qwen { asked: Vec::new(), refused: false };
    let o = run(&mut a, &mut host, "What is the capital of Thailand?", "");
    assert_eq!((o.stop, o.summary.as_str()), (Stop::Done, "Bangkok is the capital."));
    assert_eq!(host.asked.len(), 3);
    assert!(size(&host.asked[2]) < size(&host.asked[1]));
}

#[test]
fn with_native_calls_the_messages_shrink_and_keep_their_ids() {
    let cfg = Config { context_tokens: 32768, ..center() };
    let mut a = Agent::new(cfg, tools()).with_protocol(NativeProtocol);
    let _ = a.start("What is the capital of Thailand?", "");
    let Step::Run(c) = a.reply_with(Reply::default().call("call_th1", "browser_read", json!({"url": "https://th.wikipedia.org/wiki/ประเทศไทย"}))) else { panic!() };
    let first = ask_of(a.result(c.id, ToolOutput::ok(thai_page())));
    let tokens = |r: &ModelRequest| r.messages.iter().map(|m| microagent::estimate_tokens(&m.text())).sum::<usize>();
    // The page alone is more than the model can take, so it is cut from the start.
    assert!(first.messages.last().unwrap().text().contains("(cut here:"));
    let second = ask_of(a.model_failed(&overflow()));
    assert!(tokens(&second) < tokens(&first));
    assert_eq!(second.cuts, first.cuts + 1, "a planned cut");
    let last = second.messages.last().unwrap();
    assert_eq!(last.call_id, "call_th1", "the result keeps its call's id");
}

/// Runs `steps` calls with a mid-sized result each, and gives every request.
fn many_steps(history: Option<Box<dyn Fn(Agent) -> Agent>>, steps: usize) -> Vec<ModelRequest> {
    let cfg = Config { policy: Policy::TRUSTING, require_plan: false, messages: true, max_calls: 100, history_chars: 9000, ..Config::default() };
    let mut a = Agent::new(cfg, tools());
    if let Some(h) = history {
        a = h(a);
    }
    let mut out = vec![ask_of(a.start("Keep notes", ""))];
    for i in 0..steps {
        let Step::Run(c) = a.reply(&format!(r#"{{"tool":"note","args":{{"text":"note {i}"}}}}"#)) else { panic!() };
        out.push(ask_of(a.result(c.id, ToolOutput::ok("a line of the page, ".repeat(60)))));
    }
    out
}

#[test]
fn cuts_are_rare_and_large() {
    let chunks = many_steps(None, 60);
    let window = many_steps(Some(Box::new(|a: Agent| a.with_history(Window))), 60);
    let (c, w) = (chunks.last().unwrap().cuts, window.last().unwrap().cuts);
    // The room holds about nine steps; a cut keeps half of it, so one cut in five steps or fewer.
    assert!(c > 0 && c <= 12, "chunks cut {c} times in 60 steps");
    assert!(w >= 40 && w >= 4 * c, "the old window cut {w} times, chunks {c}");
    // Each cut drops about half of the history.
    for pair in chunks.windows(2) {
        if pair[1].cuts > pair[0].cuts {
            assert!(pair[1].messages.len() * 10 < pair[0].messages.len() * 7, "{} then {} messages", pair[0].messages.len(), pair[1].messages.len());
        }
    }
}

struct KeepAll;

impl History for KeepAll {
    fn name(&self) -> &str {
        "keep all"
    }
    fn start(&self, _sizes: &[usize], from: usize, _room: usize) -> usize {
        from
    }
}

#[test]
fn history_can_be_swapped() {
    let all = many_steps(Some(Box::new(|a: Agent| a.with_history(KeepAll))), 30);
    assert_eq!(all.last().unwrap().cuts, 0);
    assert_eq!(all.last().unwrap().messages.len(), 2 + 60);
}

#[test]
fn the_state_of_the_history_survives_a_snapshot() {
    let mut a = Agent::new(Config { context_tokens: 32768, ..center() }, tools()).with_protocol(NativeProtocol);
    let _ = a.start("What is the capital of Thailand?", "");
    let Step::Run(c) = a.reply_with(Reply::default().call("call_th1", "browser_read", json!({"url": "x"}))) else { panic!() };
    let _ = a.result(c.id, ToolOutput::ok(thai_page()));
    let shrunk = ask_of(a.model_failed(&overflow()));
    let mut b = Agent::restore(Config { context_tokens: 32768, ..center() }, tools(), &a.snapshot()).unwrap().with_protocol(NativeProtocol);
    assert_eq!(ask_of(b.resume()), shrunk);
    let e: Vec<&Event> = a.trace().iter().filter(|e| e.kind == "retry").collect();
    assert!(!e[0].text.contains("32768"), "the trace says what happened, not the provider's words");
}
