//! The model layer, step 6.7: a request is asked again when the model call fails, a host may use
//! another model from the second try on, and each request says what job it is for.

use microagent::{run, Agent, Config, Host, Job, Kind, ModelRequest, Policy, Risk, Specialist, Step, Stop, Tool, ToolCall, ToolOutput};
use serde_json::Value;

fn tools() -> Vec<Tool> {
    vec![Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read)]
}

/// Two models: the usual one, which is down for its first `down` requests, and a spare.
struct TwoModels {
    down: usize,
    seen: Vec<(Job, u32, &'static str)>,
    replies: Vec<&'static str>,
}

impl Host for TwoModels {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        let model = if req.attempt == 0 { "usual" } else { "spare" };
        self.seen.push((req.job, req.attempt, model));
        if model == "usual" && self.down > 0 {
            self.down -= 1;
            return Err("503 Service Unavailable: the server is overloaded (key sk-live-abc123)".into());
        }
        Ok(self.replies.remove(0).to_owned())
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok("note a says hi")
    }
}

fn config(retries: u32) -> Config {
    Config { policy: Policy::TRUSTING, require_plan: false, retries, ..Config::default() }
}

#[test]
fn a_model_that_fails_twice_then_works() {
    let mut a = Agent::new(config(2), tools());
    // The usual model fails on its first request; the spare fails once too, then works.
    let mut host = FailsTwice { calls: 0, seen: Vec::new() };
    let o = run(&mut a, &mut host, "Read a", "");
    assert_eq!((o.stop, o.summary.as_str()), (Stop::Done, "Read a."));
    assert_eq!(host.seen, [(0, "usual"), (1, "spare"), (2, "spare"), (0, "usual"), (0, "usual")]);
    let retries: Vec<&str> = a.trace().iter().filter(|e| e.kind == "retry").map(|e| e.text.as_str()).collect();
    assert_eq!(retries, ["the model call failed; asking again (attempt 2)", "the model call failed; asking again (attempt 3)"]);
    assert!(!a.trace().iter().any(|e| e.text.contains("sk-live")), "the provider's words, which may hold a key, are not in the trace");
}

/// Fails the first two times it is asked, whichever model.
struct FailsTwice {
    calls: usize,
    seen: Vec<(u32, &'static str)>,
}

impl Host for FailsTwice {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        self.seen.push((req.attempt, if req.attempt == 0 { "usual" } else { "spare" }));
        self.calls += 1;
        match self.calls {
            1 | 2 => Err("connection reset".into()),
            3 => Ok(r#"{"tool":"read","args":{"name":"a"}}"#.into()),
            4 => Ok(r#"{"tool":"read","args":{"name":"b"}}"#.into()),
            _ => Ok(r#"{"final":"Read a."}"#.into()),
        }
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok("a note")
    }
}

#[test]
fn the_spare_model_takes_over_after_a_failure() {
    let mut a = Agent::new(config(1), tools());
    let mut host = TwoModels { down: 1, seen: Vec::new(), replies: vec![r#"{"tool":"read","args":{"name":"a"}}"#, r#"{"final":"Done."}"#] };
    let o = run(&mut a, &mut host, "Read a", "");
    assert_eq!(o.stop, Stop::Done);
    assert_eq!(host.seen, [(Job::Work, 0, "usual"), (Job::Work, 1, "spare"), (Job::Work, 0, "usual")]);
}

#[test]
fn when_the_tries_run_out_the_task_ends() {
    let mut a = Agent::new(config(1), tools());
    let mut host = TwoModels { down: 9, seen: Vec::new(), replies: Vec::new() };
    let mut host2 = FailsAlways(0);
    let o = run(&mut a, &mut host2, "Read a", "");
    assert!(matches!(o.stop, Stop::Failed(ref why) if why == "connection reset"));
    assert_eq!(host2.0, 2, "the first try and one more");
    // With no retries, the first failure ends the task, as before.
    let mut b = Agent::new(config(0), tools());
    let o = run(&mut b, &mut host, "Read a", "");
    assert!(matches!(o.stop, Stop::Failed(_)));
    assert_eq!(host.seen.len(), 1);
}

struct FailsAlways(u32);

impl Host for FailsAlways {
    fn ask_model(&mut self, _: &ModelRequest) -> Result<String, String> {
        self.0 += 1;
        Err("connection reset".into())
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok("")
    }
}

#[test]
fn each_request_says_what_it_is_for() {
    // Planning, then work.
    let mut a = Agent::new(Config { policy: Policy::TRUSTING, ..Config::default() }, tools());
    let Step::Ask(r) = a.start("Read a", "") else { panic!() };
    assert_eq!(r.job, Job::Plan);
    let Step::Plan(_) = a.reply(r#"{"plan":["read a"]}"#) else { panic!() };
    let Step::Ask(r) = a.approve_plan(true) else { panic!() };
    assert_eq!((r.job, r.attempt), (Job::Work, 0));

    // A summary.
    let mut s = Agent::new(Config { summarize: true, history_chars: 300, max_calls: 40, ..config(0) }, tools());
    let mut step = s.start("Read many notes", "");
    let mut jobs = Vec::new();
    for _ in 0..30 {
        step = match step {
            Step::Ask(r) => {
                jobs.push(r.job);
                s.reply(r#"{"tool":"read","args":{"name":"a"}}"#)
            }
            Step::Summarize(r) => {
                jobs.push(r.job);
                s.summary("Notes were read.")
            }
            Step::Run(c) => s.result(c.id, ToolOutput::ok("x".repeat(100))),
            other => panic!("{other:?}"),
        };
    }
    assert!(jobs.contains(&Job::Summary) && jobs.contains(&Job::Work));

    // A specialist's work.
    let mut lead = Agent::new(config(0), tools()).with_specialists(vec![Specialist::new("reader", "Reads notes").tools(&["read"])]);
    let _ = lead.start("Have the reader read a", "");
    let Step::Run(call) = lead.reply(r#"{"tool":"delegate","args":{"to":"reader","task":"read a"}}"#) else { panic!() };
    let (_, Step::Ask(r)) = lead.start_child(&call).unwrap() else { panic!() };
    assert_eq!(r.job, Job::Helper);
}

#[test]
fn the_json_form_says_the_job_and_the_try_only_when_they_are_not_the_usual() {
    let mut a = Agent::new(config(1), tools());
    let step = a.start("Read a", "");
    let v: Value = serde_json::from_str(&a.step_json(&step)).unwrap();
    assert!(v.get("job").is_none() && v.get("attempt").is_none());
    let again = a.model_failed("timeout");
    let v: Value = serde_json::from_str(&a.step_json(&again)).unwrap();
    assert_eq!(v["attempt"], 1);
    let mut p = Agent::new(Config::default(), tools());
    let step = p.start("Read a", "");
    let v: Value = serde_json::from_str(&p.step_json(&step)).unwrap();
    assert_eq!(v["job"], "plan");
}
