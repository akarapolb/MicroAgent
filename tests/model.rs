//! The model layer, step 6.1: real messages next to the old text prompt. The old prompt stays the
//! same, letter for letter, whether a host asks for messages or not.

use microagent::{Agent, Attachment, Block, Config, Kind, ModelRequest, Policy, Risk, Role, Step, Tool, ToolOutput};

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("look", "Draw a page").arg("page", Kind::Number, "Which page").risk(Risk::Read),
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
        Tool::new("save", "Save a note").arg("name", Kind::Text, "Which note").arg("text", Kind::Text, "Its text").risk(Risk::Write),
    ]
}

fn pic(name: &str) -> Attachment {
    Attachment { name: name.into(), mime: "image/png".into(), data: "iVBORw0KGgo=".into() }
}

fn config(messages: bool) -> Config {
    let mut c = Config { policy: Policy::TRUSTING, ..Config::default() };
    c.messages = messages; // NEW
    let _ = messages;
    c
}

/// Every request the model was sent, as text: what an old host sees.
fn write(log: &mut String, step: &Step) {
    match step {
        Step::Ask(r) | Step::Summarize(r) => {
            log.push_str(&format!("=== {}\n--- system\n{}\n--- prompt\n{}\n", if matches!(step, Step::Ask(_)) { "ask" } else { "summarize" }, r.system, r.prompt));
            for p in &r.pictures {
                log.push_str(&format!("--- picture {} at {}\n", p.picture.name, p.at));
            }
        }
        other => log.push_str(&format!("=== {other:?}\n")),
    }
}

/// Feeds the model's replies; a call gets `out(n)` for the n-th call.
fn drive(agent: &mut Agent, mut step: Step, replies: &[&str], log: &mut String) -> Step {
    let mut replies = replies.iter();
    let mut n = 0;
    loop {
        write(log, &step);
        step = match step {
            Step::Ask(_) => match replies.next() {
                Some(r) => agent.reply(r),
                None => return step,
            },
            Step::Summarize(_) => agent.summary("Pages 1 and 2 were looked at; note a was read."),
            Step::Plan(_) => agent.approve_plan(true),
            Step::Run(c) => {
                n += 1;
                let out = if c.name == "look" { ToolOutput::ok(format!("page drawn, {}", "words ".repeat(40 * n))).with_pictures(vec![pic(&format!("p{n}.png"))]) } else { ToolOutput::ok(format!("note text {n}")) };
                agent.result(c.id, out)
            }
            Step::Question(_) => agent.answer("yes"),
            Step::Done(_) => return step,
            other => panic!("unexpected {other:?}"),
        };
    }
}

/// Three tasks: one with a plan, pictures, a window that leaves steps out and summaries; one in
/// a conversation with context and notes; one with a batch of calls.
fn record(messages: bool) -> String {
    let mut log = String::new();
    let mut c = Config { history_chars: 1200, summarize: true, ..config(messages) };
    c.max_pictures = 2;
    let mut a = Agent::new(c, tools()).with_memory(vec!["Pages are numbered from 1.".into()]);
    let first = a.start_with("Look at pages 1 to 4, then save a note", "Open file: book.pdf", vec![pic("cover.png")]);
    let look = |p: u32| format!(r#"{{"tool":"look","args":{{"page":{p}}}}}"#);
    let (l1, l2, l3, l4) = (look(1), look(2), look(3), look(4));
    drive(
        &mut a,
        first,
        &[r#"{"plan":["look at the pages","save a note"]}"#, &l1, &l2, &l3, &l4, r#"{"tool":"read","args":{"name":"a"}}"#, r#"{"tool":"save","args":{"name":"a","text":"seen"}}"#, r#"{"final":"Looked and saved."}"#],
        &mut log,
    );

    let mut chat = Agent::new(Config { chat: true, require_plan: false, ..config(messages) }, tools()).with_memory(vec!["Call the person Sam.".into()]);
    let first = chat.start("What does note a say?", "Selected: note a");
    drive(&mut chat, first, &[r#"{"tool":"read","args":{"name":"a"}}"#, r#"{"final":"It says hello."}"#], &mut log);
    let next = chat.say("And note b?", "Selected: note b");
    drive(&mut chat, next, &[r#"{"tool":"read","args":{"name":"b"}}"#, r#"{"final":"It says bye."}"#], &mut log);

    let mut batch = Agent::new(Config { max_batch: 3, require_plan: false, ..config(messages) }, tools());
    let first = batch.start("Read notes a and b", "");
    drive(&mut batch, first, &[r#"{"tools":[{"tool":"read","args":{"name":"a"}},{"tool":"read","args":{"name":"b"}}]}"#, r#"{"final":"Both read."}"#], &mut log);
    log
}

#[test]
fn the_old_prompt_is_the_same_letter_for_letter() {
    // Recorded from version 0.5 (commit ca733a7), before messages existed.
    let old = include_str!("fixtures/old_prompts.txt").replace("\r\n", "\n");
    assert_eq!(record(false), old, "the old prompt changed");
    assert_eq!(record(true), old, "asking for messages changed the old prompt");
}

fn ask_of(step: Step) -> ModelRequest {
    match step {
        Step::Ask(r) => r,
        other => panic!("wanted a request, got {other:?}"),
    }
}

#[test]
fn messages_are_empty_unless_the_host_asks() {
    let mut a = Agent::new(config(false), tools());
    let r = ask_of(a.start("t", ""));
    assert!(r.messages.is_empty() && r.stable == 0);
}

#[test]
fn messages_put_instructions_then_task_then_conversation() {
    let mut a = Agent::new(config(true), tools()).with_memory(vec!["a note".into()]);
    let r = ask_of(a.start_with("Look at page 1", "Open file: book.pdf", vec![pic("cover.png")]));
    assert_eq!(r.messages[0].role, Role::System);
    assert_eq!(r.messages[0].text(), r.system);
    assert_eq!(r.messages[1].role, Role::User);
    let head = r.messages[1].text();
    assert!(head.starts_with("Task: Look at page 1") && head.contains("Open file: book.pdf") && head.contains("- a note"), "{head}");
    assert!(r.messages[1].content.iter().any(|b| matches!(b, Block::File(f) if f.name == "cover.png")));
    assert_eq!(r.stable, 2);
    assert_eq!(r.messages.len(), 2, "no trailing hint: the instructions say how to reply");

    let Step::Plan(_) = a.reply(r#"{"plan":["look"]}"#) else { panic!() };
    let r = ask_of(a.approve_plan(true));
    // The approved plan is a message at the end, not a change near the start.
    let last = r.messages.last().unwrap();
    assert_eq!(last.role, Role::User);
    assert!(last.text().contains("approved the plan") && last.text().contains("1. look"));
    let Step::Run(c) = a.reply(r#"{"tool":"look","args":{"page":1}}"#) else { panic!() };
    let r = ask_of(a.result(c.id, ToolOutput::ok("a page").with_pictures(vec![pic("p1.png")])));
    let n = r.messages.len();
    assert_eq!(r.messages[n - 2].role, Role::Assistant);
    assert!(r.messages[n - 2].text().contains("\"look\""));
    let result = &r.messages[n - 1];
    assert!(result.text().starts_with("Result: a page\n[picture: p1.png]"));
    assert!(matches!(&result.content[1], Block::File(f) if f.name == "p1.png"));
}

#[test]
fn in_a_conversation_the_context_goes_with_each_message() {
    let mut a = Agent::new(Config { chat: true, require_plan: false, ..config(true) }, tools());
    let r = ask_of(a.start("Hi", "Selected: A1"));
    let texts: Vec<String> = r.messages.iter().map(|m| m.text()).collect();
    assert_eq!(texts[1..], ["What is open in the app now:\nSelected: A1".to_owned(), "Hi".to_owned()]);
    let Step::Done(_) = a.reply(r#"{"final":"Hello."}"#) else { panic!() };
    let r2 = ask_of(a.say("Thanks", "Selected: B2"));
    assert_eq!(r2.messages[..r.messages.len()], r.messages[..], "the beginning stays the same");
    let texts: Vec<String> = r2.messages.iter().map(|m| m.text()).collect();
    assert!(texts.ends_with(&["What is open in the app now:\nSelected: B2".to_owned(), "Thanks".to_owned()]));
}

#[test]
fn messages_survive_a_snapshot() {
    let mut a = Agent::new(config(true), tools());
    let _ = a.start("t", "");
    let Step::Plan(_) = a.reply(r#"{"plan":["look"]}"#) else { panic!() };
    let r = ask_of(a.approve_plan(true));
    let mut b = Agent::restore(config(true), tools(), &a.snapshot()).unwrap();
    assert_eq!(ask_of(b.resume()), r);
}
