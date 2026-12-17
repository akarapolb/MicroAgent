//! The model layer, step 6.6: limits in tokens and money, from the usage the host passes in with
//! each reply, and a last reply kept in reserve, so a task at its limit still ends with an answer.

use microagent::{Agent, Config, Kind, ModelRequest, Policy, Price, Reply, Risk, Step, Stop, Tool, ToolOutput, Usage};

fn tools() -> Vec<Tool> {
    vec![Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read)]
}

fn config() -> Config {
    Config { policy: Policy::TRUSTING, require_plan: false, ..Config::default() }
}

fn read(n: u32) -> String {
    format!(r#"{{"tool":"read","args":{{"name":"n{n}"}}}}"#)
}

fn used(input: u64, cached: u64, output: u64) -> Usage {
    Usage { input, cached, output }
}

/// Answers each call; the model keeps reading, 2,000 tokens in and 100 out each time, until it is
/// told to stop. Returns the end and the last request.
fn keep_reading(a: &mut Agent) -> (microagent::Outcome, ModelRequest) {
    let mut step = a.start("Read every note", "");
    let mut last = None;
    for n in 0.. {
        step = match step {
            Step::Ask(r) => {
                let told_to_stop = r.prompt.contains("Call no more tools");
                last = Some(r);
                let reply = if told_to_stop { Reply::text(r#"{"final":"Read the first notes; the rest are left."}"#) } else { Reply::text(&read(n)) };
                a.reply_with(reply.usage(used(2000, 1500, 100)))
            }
            Step::Run(c) => a.result(c.id, ToolOutput::ok("a note")),
            Step::Done(o) => return (o, last.unwrap()),
            other => panic!("unexpected {other:?}"),
        };
    }
    unreachable!()
}

#[test]
fn a_task_at_its_token_limit_still_ends_with_an_answer() {
    let mut a = Agent::new(Config { token_limit: 7000, reserve: true, ..config() }, tools());
    let (o, last) = keep_reading(&mut a);
    assert_eq!(o.stop, Stop::Limit("token".into()));
    assert_eq!(o.summary, "Read the first notes; the rest are left.");
    assert!(last.prompt.contains("You have reached the token limit for this task."));
    // 2,100 tokens a reply: the fourth one passes 7,000. Its call still runs (its tokens are spent
    // already); before the next request the limit is seen, and a fifth reply gives the answer.
    assert_eq!(a.calls(), 4);
    assert_eq!(a.spent().0, used(10_000, 7_500, 500));
    assert!(a.trace().iter().any(|e| e.kind == "limit"));
}

#[test]
fn without_the_reserve_the_task_ends_at_the_limit() {
    let mut a = Agent::new(Config { token_limit: 7000, ..config() }, tools());
    let (o, _) = keep_reading(&mut a);
    assert_eq!((&o.stop, o.summary.as_str()), (&Stop::Limit("token".into()), ""));
    assert_eq!(o.stop.label(), "stopped at the token limit");
}

#[test]
fn a_limit_in_money() {
    // $3 a million in, $0.30 cached, $15 out: each reply costs 0.0015 + 0.00045 + 0.0015 = $0.00345.
    let price = Price { input: 3.0, cached: 0.3, output: 15.0 };
    let mut a = Agent::new(Config { cost_limit: 0.01, price, reserve: true, ..config() }, tools());
    let (o, _) = keep_reading(&mut a);
    assert_eq!(o.stop, Stop::Limit("cost".into()));
    assert!(!o.summary.is_empty());
    let cost = a.spent().1;
    assert!((cost - 4.0 * 0.00345).abs() < 1e-9, "{cost}");
}

#[test]
fn at_the_call_limit_the_reserve_gives_an_answer() {
    let mut a = Agent::new(Config { max_calls: 2, reserve: true, ..config() }, tools());
    let (o, last) = keep_reading(&mut a);
    assert_eq!(o.stop, Stop::CallLimit);
    assert_eq!(o.summary, "Read the first notes; the rest are left.");
    assert_eq!(a.calls(), 2);
    assert!(last.prompt.contains("Not done: no calls are left."));
    assert!(last.prompt.contains("This task is near its limit."), "told to finish before the limit");
}

#[test]
fn the_call_limit_without_the_reserve_is_as_before() {
    let mut a = Agent::new(Config { max_calls: 2, ..config() }, tools());
    let (o, last) = keep_reading(&mut a);
    assert_eq!((o.stop, o.summary.as_str(), a.calls()), (Stop::CallLimit, "", 2));
    assert!(!last.prompt.contains("near its limit"));
}

#[test]
fn a_model_that_calls_a_tool_in_its_last_reply_ends_without_it() {
    let mut a = Agent::new(Config { max_calls: 1, reserve: true, ..config() }, tools());
    let _ = a.start("Read every note", "");
    let Step::Run(c) = a.reply(&read(1)) else { panic!() };
    let _ = a.result(c.id, ToolOutput::ok("a note"));
    let Step::Ask(_) = a.reply(&read(2)) else { panic!("the last reply is asked for") };
    let Step::Done(o) = a.reply(&read(3)) else { panic!("no call is run") };
    assert_eq!((o.stop, a.calls()), (Stop::CallLimit, 1));
}

#[test]
fn what_was_spent_survives_a_snapshot() {
    let mut a = Agent::new(Config { token_limit: 100_000, ..config() }, tools());
    let _ = a.start("Read", "");
    let Step::Run(_) = a.reply_with(Reply::text(&read(1)).usage(used(900, 0, 50))) else { panic!() };
    let b = Agent::restore(Config { token_limit: 100_000, ..config() }, tools(), &a.snapshot()).unwrap();
    assert_eq!(b.spent(), a.spent());
}

#[test]
fn each_message_in_a_conversation_has_its_own_limit() {
    let mut a = Agent::new(Config { chat: true, token_limit: 5000, ..config() }, tools());
    let _ = a.start("Hi", "");
    let Step::Done(o) = a.reply_with(Reply::text(r#"{"final":"Hello."}"#).usage(used(4000, 0, 100))) else { panic!() };
    assert_eq!(o.stop, Stop::Done);
    let Step::Ask(_) = a.say("Thanks", "") else { panic!("a new message starts with nothing spent") };
    assert_eq!(a.spent().0, Usage::default());
}
