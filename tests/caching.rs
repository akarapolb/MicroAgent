//! The model layer, step 6.5: the caching rules. A provider charges less for a beginning that is
//! exactly the same as last time, so the messages only grow at the end. Every scene here checks
//! each request against the one before: unless a planned cut came between them, the new messages
//! begin with all of the old ones, and the instructions and tools never change.

use microagent::{Agent, Attachment, Config, Kind, ModelRequest, NativeProtocol, Policy, Reply, Risk, Skill, Step, Tool, ToolOutput};
use serde_json::json;

/// Why `next` does not keep `prev`'s beginning, if it does not.
fn kept(prev: &ModelRequest, next: &ModelRequest) -> Result<(), String> {
    if next.messages[..next.stable] != prev.messages[..prev.stable] || next.stable != prev.stable {
        return Err("the instructions or the task changed".into());
    }
    if next.tools != prev.tools {
        return Err("the tools changed".into());
    }
    if next.cuts < prev.cuts {
        return Err("the count of cuts went down".into());
    }
    if next.cuts == prev.cuts {
        if next.messages.len() < prev.messages.len() {
            return Err(format!("{} messages became {} without a planned cut", prev.messages.len(), next.messages.len()));
        }
        if let Some(i) = (0..prev.messages.len()).find(|&i| prev.messages[i] != next.messages[i]) {
            return Err(format!("message {i} changed without a planned cut:\n{:?}\nbecame\n{:?}", prev.messages[i], next.messages[i]));
        }
    }
    Ok(())
}

fn check_all(asked: &[ModelRequest]) -> usize {
    assert!(asked.len() > 1);
    for pair in asked.windows(2) {
        if let Err(why) = kept(&pair[0], &pair[1]) {
            panic!("{why}");
        }
    }
    asked.last().unwrap().cuts as usize
}

fn pic(name: &str) -> Attachment {
    Attachment { name: name.into(), mime: "image/png".into(), data: format!("data-of-{name}") }
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("look", "Draw a page").arg("page", Kind::Number, "Which page").risk(Risk::Read),
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
        Tool::new("save", "Save a note").arg("name", Kind::Text, "Which note").arg("text", Kind::Text, "Its text").risk(Risk::Write),
    ]
}

fn config() -> Config {
    Config { policy: Policy::TRUSTING, messages: true, max_pictures: 2, max_batch: 3, max_calls: 40, ..Config::default() }
}

/// Drives the agent with `replies`, answering every step, and gives every request the model got.
fn drive(agent: &mut Agent, first: Step, replies: Vec<Reply>) -> Vec<ModelRequest> {
    let mut asked = Vec::new();
    let mut replies = replies.into_iter();
    let mut step = first;
    let mut n = 0;
    loop {
        step = match step {
            Step::Ask(r) => {
                asked.push(r);
                match replies.next() {
                    Some(reply) => agent.reply_with(reply),
                    None => return asked,
                }
            }
            Step::Summarize(_) => agent.summary("Earlier pages were looked at."),
            Step::Plan(_) => agent.approve_plan(true),
            Step::Question(_) => agent.answer("page 7"),
            Step::Run(c) => {
                n += 1;
                let out = if c.name == "look" { ToolOutput::ok(format!("page {n} drawn")).with_pictures(vec![pic(&format!("p{n}.png"))]) } else { ToolOutput::ok(format!("note {n}: {}", "text ".repeat(20))) };
                agent.result(c.id, out)
            }
            Step::Done(_) => return asked,
            other => panic!("unexpected {other:?}"),
        };
    }
}

fn t(s: &str) -> Reply {
    Reply::text(s)
}

fn look(p: u32) -> Reply {
    t(&format!(r#"{{"tool":"look","args":{{"page":{p}}}}}"#))
}

/// A long task: a plan, skills, notes, a question, a batch and many pictures.
fn long_task(agent: &mut Agent) -> Vec<ModelRequest> {
    let first = agent.start_with("Check pages 1 to 8 and save a note", "Open file: book.pdf", vec![pic("cover.png")]);
    let mut replies = vec![
        t(r#"{"tool":"use_skill","args":{"name":"proofing"}}"#),
        t(r#"{"plan":["look at the pages","save a note"]}"#),
        t(r#"{"tool":"remember","args":{"note":"The book has 8 pages."}}"#),
        t(r#"{"tool":"ask_user","args":{"question":"Which page matters most?"}}"#),
    ];
    replies.extend((1..=8).map(look));
    replies.push(t(r#"{"tools":[{"tool":"read","args":{"name":"a"}},{"tool":"read","args":{"name":"b"}}]}"#));
    replies.push(t(r#"{"tool":"save","args":{"name":"a","text":"checked"}}"#));
    replies.push(t(r#"{"final":"Checked all pages."}"#));
    drive(agent, first, replies)
}

fn with_all(agent: Agent) -> Agent {
    agent.with_skills(vec![Skill::new("proofing", "Use when checking pages.", "Look for typos.")]).with_memory(vec!["Pages are numbered from 1.".into()]).with_questions()
}

#[test]
fn a_long_task_only_grows_at_the_end() {
    let mut a = with_all(Agent::new(config(), tools()));
    let asked = long_task(&mut a);
    let cuts = check_all(&asked);
    // Eight pictures with a limit of two: dropped in two large steps, not six small ones; with the
    // history's own cuts (a picture counts for 1,000 tokens), at most four.
    assert!((1..=4).contains(&cuts), "{cuts} cuts");
    assert!(!asked.last().unwrap().messages[1].text().contains("8 pages"), "a note kept during the task stays in the history");
}

#[test]
fn the_same_with_native_calls() {
    let mut a = with_all(Agent::new(config(), tools())).with_protocol(NativeProtocol);
    let first = a.start("Check pages 1 to 3", "");
    let mut replies = vec![Reply::default().call("c0", "propose_plan", json!({"steps": ["look", "save"]}))];
    replies.extend((1..=3).map(|p| Reply::default().call(&format!("c{p}"), "look", json!({ "page": p }))));
    replies.push(Reply::default().call("c8", "read", json!({"name": "a"})).call("c9", "read", json!({"name": "b"})));
    replies.push(Reply::text("Checked the pages."));
    check_all(&drive(&mut a, first, replies));
}

#[test]
fn a_conversation_only_grows_at_the_end() {
    let mut a = with_all(Agent::new(Config { chat: true, require_plan: false, ..config() }, tools()));
    let mut asked = Vec::new();
    let first = a.start("What does note a say?", "Selected: note a");
    asked.extend(drive(&mut a, first, vec![t(r#"{"tool":"read","args":{"name":"a"}}"#), t(r#"{"final":"It says hi."}"#)]));
    for (i, note) in ["b", "c", "d"].iter().enumerate() {
        let next = a.say(&format!("And note {note}?"), &format!("Selected: note {note}, row {i}"));
        asked.extend(drive(&mut a, next, vec![t(&format!(r#"{{"tool":"read","args":{{"name":"{note}"}}}}"#)), t(r#"{"final":"Done."}"#)]));
    }
    check_all(&asked);
}

#[test]
fn summaries_and_cuts_are_planned() {
    let cfg = Config { summarize: true, history_chars: 1500, require_plan: false, ..config() };
    let mut a = Agent::new(cfg, tools());
    let first = a.start("Read twenty notes", "");
    let replies: Vec<Reply> = (0..20).map(|i| t(&format!(r#"{{"tool":"read","args":{{"name":"n{i}"}}}}"#))).chain([t(r#"{"final":"Read."}"#)]).collect();
    let asked = drive(&mut a, first, replies);
    assert!(check_all(&asked) >= 2);
    assert!(asked.iter().any(|r| r.messages.iter().any(|m| m.text().starts_with("Summary of the earlier steps"))));
}

#[test]
fn a_shrink_after_too_long_is_a_planned_cut() {
    let mut a = Agent::new(Config { require_plan: false, ..config() }, tools());
    let Step::Ask(r1) = a.start("Read a", "") else { panic!() };
    let Step::Run(c) = a.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    let Step::Ask(r2) = a.result(c.id, ToolOutput::ok("x".repeat(20_000))) else { panic!() };
    let Step::Ask(r3) = a.model_failed("This model's maximum context length is 32768 tokens. However, you requested 40000 tokens") else { panic!() };
    check_all(&[r1, r2, r3]);
}

#[test]
#[should_panic(expected = "changed without a planned cut")]
fn the_check_fails_when_the_beginning_changes() {
    let mut a = Agent::new(Config { require_plan: false, ..config() }, tools());
    let Step::Ask(r1) = a.start("Read a", "") else { panic!() };
    let Step::Run(c) = a.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    let Step::Ask(r2) = a.result(c.id, ToolOutput::ok("note a")) else { panic!() };
    // A beginning that changed with no cut: as if an old line were rewritten.
    let mut bad = r2.clone();
    bad.messages[2] = microagent::Message::new(microagent::Role::Assistant, r#"{"tool":"read","args":{"name":"b"}}"#);
    check_all(&[r1, r2, bad]);
}
