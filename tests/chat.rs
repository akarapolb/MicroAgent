//! Talking with the agent: a plan that lets the model look and ask before it plans, a few small edits
//! that need no plan, your own words for the question tool, and a conversation that goes on after the
//! agent has finished (`Config::chat` and `Agent::say`).

use microagent::{run, say, Agent, Config, Event, Host, Kind, ModelRequest, Policy, Risk, Specialist, Step, Stop, Tool, ToolCall, ToolOutput};

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
        Tool::new("save", "Save a note").arg("name", Kind::Text, "Which note").arg("text", Kind::Text, "Its text").risk(Risk::Write),
        Tool::new("new_note", "Make a new note").arg("name", Kind::Text, "Its name").risk(Risk::Create),
        Tool::new("email", "Send an email").arg("to", Kind::Text, "Address").risk(Risk::Outside),
    ]
}

fn skill(name: &str) -> microagent::Skill {
    microagent::Skill::new(name, &format!("Use when the work is {name}."), &format!("Rules for {name}: be exact."))
}

fn trusting() -> Config {
    Config { policy: Policy::TRUSTING, ..Config::default() }
}

/// A conversation: the transcript is kept, and changes run without asking.
fn talking() -> Config {
    Config { chat: true, ..trusting() }
}

fn ask_of(step: Step) -> ModelRequest {
    match step {
        Step::Ask(req) => req,
        other => panic!("wanted a request for the model, got {other:?}"),
    }
}

/// Asserts that `parts` come in this order in `text`.
fn in_order(text: &str, parts: &[&str]) {
    let mut from = 0;
    for part in parts {
        match text[from..].find(part) {
            Some(i) => from += i + part.len(),
            None => panic!("{part:?} is not there, in order, in:\n{text}"),
        }
    }
}

// ---------------------------------------------------------------- looking and asking before the plan

#[test]
fn the_new_options_are_off_and_change_nothing_by_default() {
    let d = Config::default();
    assert!(!d.look_first && d.small_edits == 0 && d.question_help.is_empty() && !d.chat);
    let mut agent = Agent::new(Config::default(), tools());
    let req = ask_of(agent.start("t", ""));
    assert!(req.system.starts_with("You carry out a task one step at a time."));
    assert!(req.system.contains("First reply:") && req.system.contains("{\"final\":\"one or two sentences on what was done\"}"));
    assert_eq!(req.prompt, "Task: t\n\nReply with the plan.");
}

#[test]
fn without_look_first_even_asking_waits_for_the_plan() {
    let mut agent = Agent::new(trusting(), tools()).with_questions();
    agent.start("t", "");
    let req = ask_of(agent.reply(r#"{"tool":"ask_user","args":{"question":"Who?"}}"#));
    assert!(req.prompt.contains("make a plan first") && req.prompt.ends_with("Reply with the plan."), "{}", req.prompt);
}

#[test]
fn with_look_first_the_model_may_read_load_skills_and_ask_before_the_plan() {
    let cfg = Config { look_first: true, ..trusting() };
    let mut agent = Agent::new(cfg, tools()).with_questions().with_skills(vec![skill("slide-craft")]);
    let req = ask_of(agent.start("Make a deck", "Notes: a, b"));
    assert!(req.system.contains("Until the plan is approved you may look with the read-only tools below, load skills and ask the person questions."), "{}", req.system);
    assert!(req.system.contains(r#"reply {"plan":["short step", ...]} with at most 8 steps; it is carried out once the person approves it"#), "{}", req.system);
    assert!(req.prompt.ends_with("Reply with a tool call, the plan, or the final."), "{}", req.prompt);
    // Looking runs at once.
    let Step::Run(c) = agent.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!("a read waits for the plan") };
    let req = ask_of(agent.result(c.id, ToolOutput::ok("note a says hello")));
    assert!(!req.prompt.contains("make a plan first"));
    // A skill can be read.
    let req = ask_of(agent.reply(r#"{"tool":"use_skill","args":{"name":"slide-craft"}}"#));
    assert!(req.prompt.contains("Skill slide-craft:"), "{}", req.prompt);
    // The person can be asked, and answers.
    let Step::Question(q) = agent.reply(r#"{"tool":"ask_user","args":{"question":"Who is it for?"}}"#) else { panic!("a question waits for the plan") };
    assert_eq!(q, "Who is it for?");
    let req = ask_of(agent.answer("The board"));
    assert!(req.prompt.contains("The person answered: The board"));
    // Then the plan, which the person approves; only the read was a call.
    let Step::Plan(steps) = agent.reply(r#"{"plan":["write the deck"]}"#) else { panic!() };
    assert_eq!(steps, vec!["write the deck"]);
    let req = ask_of(agent.approve_plan(true));
    assert!(req.prompt.contains("Approved plan:\n1. write the deck") && req.prompt.ends_with("Reply with the next tool call, or the final."));
    assert_eq!(agent.calls(), 1);
}

#[test]
fn looking_first_does_not_let_changes_through_before_the_plan() {
    let crew = vec![Specialist::new("writer", "Saves notes").tools(&["save"])];
    let mut agent = Agent::new(Config { look_first: true, ..trusting() }, tools()).with_specialists(crew);
    agent.start("t", "");
    for call in [
        r#"{"tool":"save","args":{"name":"a","text":"x"}}"#,
        r#"{"tool":"new_note","args":{"name":"a"}}"#,
        r#"{"tool":"email","args":{"to":"me@example.com"}}"#,
        // A delegation is a read as far as its risk goes, but it does the work of a change.
        r#"{"tool":"delegate","args":{"to":"writer","task":"save a note"}}"#,
    ] {
        let req = ask_of(agent.reply(call));
        assert!(req.prompt.contains("make a plan first"), "{call}: {}", req.prompt);
    }
    assert_eq!(agent.calls(), 0);
}

#[test]
fn before_the_plan_a_batch_may_only_look() {
    let mut agent = Agent::new(Config { look_first: true, max_batch: 3, ..trusting() }, tools());
    agent.start("t", "");
    let req = ask_of(agent.reply(r#"{"tools":[{"tool":"read","args":{"name":"a"}},{"tool":"save","args":{"name":"a","text":"x"}}]}"#));
    assert!(req.prompt.contains("make a plan first"));
    let Step::Run(first) = agent.reply(r#"{"tools":[{"tool":"read","args":{"name":"a"}},{"tool":"read","args":{"name":"b"}}]}"#) else { panic!() };
    assert_eq!((first.name.as_str(), agent.queued().len()), ("read", 1));
}

#[test]
fn a_few_small_edits_may_be_made_before_a_plan() {
    let mut agent = Agent::new(Config { small_edits: 2, ..trusting() }, tools());
    let req = ask_of(agent.start("Fix the notes", ""));
    assert!(req.system.contains("Until the plan is approved you may make up to 2 small changes that need no plan."), "{}", req.system);
    assert!(req.prompt.ends_with("Reply with a tool call, the plan, or the final."));
    for i in 0..2 {
        let Step::Run(c) = agent.reply(&format!(r#"{{"tool":"save","args":{{"name":"n{i}","text":"x"}}}}"#)) else { panic!("edit {i} waits for a plan") };
        ask_of(agent.result(c.id, ToolOutput::ok("saved")));
    }
    // The third is more than a small change.
    let req = ask_of(agent.reply(r#"{"tool":"save","args":{"name":"n2","text":"x"}}"#));
    assert!(req.prompt.contains("more than a small change"), "{}", req.prompt);
    // Making something new, and (without look_first) reading, still wait for the plan.
    let req = ask_of(agent.reply(r#"{"tool":"new_note","args":{"name":"z"}}"#));
    assert!(req.prompt.contains("make a plan first"));
    let req = ask_of(agent.reply(r#"{"tool":"read","args":{"name":"a"}}"#));
    assert!(req.prompt.contains("make a plan first"));
    // After a plan, anything goes.
    let Step::Plan(_) = agent.reply(r#"{"plan":["the rest"]}"#) else { panic!() };
    ask_of(agent.approve_plan(true));
    assert!(matches!(agent.reply(r#"{"tool":"save","args":{"name":"n2","text":"x"}}"#), Step::Run(_)));
}

#[test]
fn small_edits_used_survive_a_restart() {
    let cfg = || Config { small_edits: 1, ..trusting() };
    let mut agent = Agent::new(cfg(), tools());
    agent.start("t", "");
    let Step::Run(c) = agent.reply(r#"{"tool":"save","args":{"name":"a","text":"x"}}"#) else { panic!() };
    agent.result(c.id, ToolOutput::ok("saved"));
    let mut back = Agent::restore(cfg(), tools(), &agent.snapshot()).unwrap();
    let req = ask_of(back.reply(r#"{"tool":"save","args":{"name":"b","text":"x"}}"#));
    assert!(req.prompt.contains("more than a small change"), "{}", req.prompt);
}

#[test]
fn calls_made_before_the_plan_are_not_counted_as_steps_of_it() {
    let mut agent = Agent::new(Config { look_first: true, ..trusting() }, tools());
    agent.start("Update the notes", "");
    for i in 0..3 {
        let Step::Run(c) = agent.reply(&format!(r#"{{"tool":"read","args":{{"name":"n{i}"}}}}"#)) else { panic!() };
        agent.result(c.id, ToolOutput::ok("x"));
    }
    agent.reply(r#"{"plan":["update a","update b","update c"]}"#);
    agent.approve_plan(true);
    let Step::Run(c) = agent.reply(r#"{"tool":"save","args":{"name":"a","text":"x"}}"#) else { panic!() };
    agent.result(c.id, ToolOutput::ok("saved"));
    // Four calls were made, but one for the plan: done too early.
    let req = ask_of(agent.reply(r#"{"final":"done"}"#));
    assert!(req.prompt.contains("only 1 tool call were made for a plan of 3 steps"), "{}", req.prompt);
    assert!(agent.trace().iter().any(|e| e.kind == "check" && e.text == "1 calls for a plan of 3 steps"));
}

// ---------------------------------------------------------------- the question tool

#[test]
fn the_question_tool_can_have_your_own_words_and_carry_several_questions() {
    let help = "Ask the person up to five short questions in one call, one to a line, numbered.";
    let cfg = Config { require_plan: false, question_help: help.into(), ..trusting() };
    let mut agent = Agent::new(cfg.clone(), tools()).with_questions();
    let req = ask_of(agent.start("t", ""));
    assert!(req.system.contains(help) && req.system.contains("What to ask, as the description says"));
    assert!(!req.system.contains("one short question when the task cannot go on"));
    let Step::Question(q) = agent.reply(r#"{"tool":"ask_user","args":{"question":"1. Who reads it?\n2. By when?"}}"#) else { panic!() };
    assert_eq!(q, "1. Who reads it?\n2. By when?");
    // The words come back after a restart, because the same config is given again.
    let mut back = Agent::restore(cfg, tools(), &agent.snapshot()).unwrap();
    assert!(matches!(back.resume(), Step::Question(ref again) if *again == q));
    let req = ask_of(back.answer("1. The board\n2. Friday"));
    assert!(req.system.contains(help));
    assert!(req.prompt.contains("The person answered: 1. The board\n2. Friday"), "{}", req.prompt);
    // Without your words: the stock ones.
    let mut plain = Agent::new(Config { require_plan: false, ..trusting() }, tools()).with_questions();
    let req = ask_of(plain.start("t", ""));
    assert!(req.system.contains("Ask the person one short question") && req.system.contains("The question, in one sentence"));
}

// ---------------------------------------------------------------- a conversation

#[test]
fn a_conversation_carries_on_after_the_agent_has_finished() {
    let mut agent = Agent::new(Config { require_plan: false, max_calls: 1, ..talking() }, tools());
    let first = ask_of(agent.start("List the notes", "Open: sheet one"));
    assert!(!first.prompt.contains("Task:"), "{}", first.prompt);
    assert!(first.prompt.contains("Open: sheet one") && first.prompt.contains("Person: List the notes"));
    assert!(first.system.contains("You talk with a person") && first.system.contains("your reply to the person"));
    let Step::Run(c) = agent.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    ask_of(agent.result(c.id, ToolOutput::ok("note a says hello")));
    let Step::Done(o) = agent.reply(r#"{"final":"Note a says hello."}"#) else { panic!() };
    assert_eq!((o.summary.as_str(), o.calls), ("Note a says hello.", 1));
    // The person says more: the whole conversation is in front of the model, and what is open now.
    let second = ask_of(agent.say("Shorten it", "Open: sheet two"));
    let p = &second.prompt;
    assert!(p.contains("Open: sheet two") && !p.contains("Open: sheet one") && !p.contains("Task:"), "{p}");
    in_order(
        p,
        &[
            "Person: List the notes",
            r#"You: {"args":{"name":"a"},"tool":"read"}"#,
            "Result: note a says hello",
            r#"You: {"final":"Note a says hello."}"#,
            "Person: Shorten it",
            "Reply with the next tool call, or the final.",
        ],
    );
    assert!(agent.trace().iter().any(|e| e.kind == "say" && e.text == "Shorten it"));
    // The count of calls starts again (the limit is one).
    let Step::Run(c) = agent.reply(r#"{"tool":"read","args":{"name":"b"}}"#) else { panic!("the calls start again") };
    assert_eq!(agent.calls(), 1);
    ask_of(agent.result(c.id, ToolOutput::ok("note b")));
    let Step::Done(o) = agent.reply(r#"{"final":"Shortened."}"#) else { panic!() };
    assert_eq!(o.calls, 1);
}

#[test]
fn a_conversation_keeps_the_questions_the_answers_and_the_plan() {
    let mut agent = Agent::new(Config { look_first: true, ..talking() }, tools()).with_questions();
    agent.start("Write the proposal", "");
    let Step::Question(_) = agent.reply(r#"{"tool":"ask_user","args":{"question":"Who is it for?"}}"#) else { panic!() };
    ask_of(agent.answer("The board"));
    let Step::Plan(_) = agent.reply(r#"{"plan":["draft it"]}"#) else { panic!() };
    ask_of(agent.approve_plan(true));
    let Step::Run(c) = agent.reply(r#"{"tool":"save","args":{"name":"p","text":"x"}}"#) else { panic!() };
    ask_of(agent.result(c.id, ToolOutput::ok("saved")));
    let Step::Done(_) = agent.reply(r#"{"final":"Drafted."}"#) else { panic!() };
    let req = ask_of(agent.say("Make it shorter", ""));
    in_order(
        &req.prompt,
        &[
            "Person: Write the proposal",
            r#"You: {"tool":"ask_user""#,
            "Result: The person answered: The board",
            r#"You: {"plan":["draft it"]}"#,
            "Result: The person approved the plan. Carry it out.",
            r#"You: {"args":{"name":"p","text":"x"},"tool":"save"}"#,
            "Result: saved",
            r#"You: {"final":"Drafted."}"#,
            "Person: Make it shorter",
        ],
    );
    // A new message needs a plan of its own, and the small edits allowed start again.
    assert!(!req.prompt.contains("Approved plan:"));
    assert!(req.prompt.ends_with("Reply with a tool call, the plan, or the final."), "{}", req.prompt);
    let again = ask_of(agent.reply(r#"{"tool":"save","args":{"name":"p","text":"y"}}"#));
    assert!(again.prompt.contains("make a plan first"));
}

#[test]
fn a_conversation_goes_on_after_a_task_that_did_not_end_well() {
    // The call limit.
    let mut agent = Agent::new(Config { require_plan: false, max_calls: 1, ..talking() }, tools());
    agent.start("t", "");
    let Step::Run(c) = agent.reply(r#"{"tool":"read","args":{"name":"a"}}"#) else { panic!() };
    agent.result(c.id, ToolOutput::ok("x"));
    let Step::Done(o) = agent.reply(r#"{"tool":"read","args":{"name":"b"}}"#) else { panic!() };
    assert_eq!(o.stop, Stop::CallLimit);
    let req = ask_of(agent.say("Carry on", ""));
    assert!(req.prompt.contains("Result: That task ended: stopped at the call limit."), "{}", req.prompt);
    // Stop pressed.
    let mut stopped = Agent::new(Config { require_plan: false, ..talking() }, tools());
    stopped.start("t", "");
    stopped.stop();
    let req = ask_of(stopped.say("Sorry, go on", ""));
    assert!(req.prompt.contains("Result: That task ended: stopped.") && req.prompt.contains("Person: Sorry, go on"));
    // A plan the person did not approve: they can say what to change.
    let mut declined = Agent::new(talking(), tools());
    declined.start("Plan the move", "");
    declined.reply(r#"{"plan":["pack","ship"]}"#);
    declined.approve_plan(false);
    let req = ask_of(declined.say("Leave out shipping", ""));
    in_order(&req.prompt, &["Person: Plan the move", r#"You: {"plan":["pack","ship"]}"#, "Result: That task ended: plan not approved.", "Person: Leave out shipping"]);
    // A model call that failed.
    let mut failed = Agent::new(Config { require_plan: false, ..talking() }, tools());
    failed.start("t", "");
    failed.fail("the network is down");
    let req = ask_of(failed.say("Try again", ""));
    assert!(req.prompt.contains("Result: That task ended: stopped: the network is down."), "{}", req.prompt);
}

#[test]
fn what_the_person_said_last_is_always_shown_however_much_came_after_it() {
    let cfg = Config { require_plan: false, history_chars: 100, max_calls: 40, ..talking() };
    let mut agent = Agent::new(cfg, tools());
    agent.start("first", "");
    agent.reply(r#"{"final":"ok"}"#);
    ask_of(agent.say("the latest question", ""));
    let mut last = String::new();
    for i in 0..4 {
        let Step::Run(c) = agent.reply(&format!(r#"{{"tool":"read","args":{{"name":"n{i}"}}}}"#)) else { panic!() };
        last = ask_of(agent.result(c.id, ToolOutput::ok("z".repeat(400)))).prompt;
    }
    // The window is the newest turns that fit, as for any task; the latest message is told above it.
    assert!(last.contains("The person's latest message, from before the steps below: the latest question"), "{last}");
    assert!(last.contains("(earlier part of the conversation left out)") && !last.contains("Person: first"), "{last}");
    assert!(last.len() < 2000, "the history is still trimmed: {} characters", last.len());
    // While it is in the window it is not told twice.
    let mut agent = Agent::new(Config { require_plan: false, ..talking() }, tools());
    agent.start("first", "");
    agent.reply(r#"{"final":"ok"}"#);
    let req = ask_of(agent.say("the latest question", ""));
    assert!(req.prompt.contains("Person: the latest question") && !req.prompt.contains("from before the steps below"), "{}", req.prompt);
}

#[test]
fn a_long_first_task_is_still_trimmed_and_summarised_in_a_conversation() {
    let long = |summarize: bool| {
        let cfg = Config { require_plan: false, summarize, history_chars: 1500, max_calls: 40, ..talking() };
        let mut agent = Agent::new(cfg, tools());
        let mut step = agent.start("Audit the notes", "");
        for i in 0..12 {
            let Step::Ask(_) = step else { return (agent, step) };
            let Step::Run(c) = agent.reply(&format!(r#"{{"tool":"read","args":{{"name":"note{i}"}}}}"#)) else { panic!() };
            step = agent.result(c.id, ToolOutput::ok(format!("note{i} says {}", "x".repeat(300))));
        }
        (agent, step)
    };
    // Asked to summarise, it does, and the summary is of the conversation.
    let (mut agent, step) = long(true);
    let Step::Summarize(req) = step else { panic!("{step:?}") };
    assert!(req.prompt.starts_with("A conversation with a person.") && req.prompt.contains("Person: Audit the notes"), "{}", req.prompt);
    let Step::Ask(next) = agent.summary("The person asked for an audit of the notes; the first nine were read.") else { panic!() };
    assert!(next.prompt.contains("Summary of the earlier conversation:") && !next.prompt.contains("note0 says"));
    assert!(next.prompt.contains("The person's latest message, from before the steps below: Audit the notes"), "{}", next.prompt);
    // Not asked to: the older steps are left out of what is sent, and the message is still told.
    let (_, step) = long(false);
    let Step::Ask(req) = step else { panic!("{step:?}") };
    assert!(req.prompt.len() < 3500 && !req.prompt.contains("note0 says"), "{} characters", req.prompt.len());
    assert!(req.prompt.contains("The person's latest message, from before the steps below: Audit the notes"), "{}", req.prompt);
}

/// Answers any request for a summary the way a host would, and gives the request for the model that follows.
fn settle(agent: &mut Agent, mut step: Step) -> ModelRequest {
    while let Step::Summarize(_) = step {
        step = agent.summary("A short summary of the work so far.");
    }
    ask_of(step)
}

#[test]
fn a_long_conversation_is_summarised_and_the_next_message_is_never_part_of_the_summary() {
    let cfg = Config { require_plan: false, summarize: true, history_chars: 900, max_calls: 40, ..talking() };
    let mut agent = Agent::new(cfg, tools());
    let mut step = agent.start("Audit the notes", "");
    for i in 0..6 {
        let req = settle(&mut agent, step);
        assert!(req.prompt.contains("Audit the notes"), "the task is always there: {}", req.prompt);
        let Step::Run(c) = agent.reply(&format!(r#"{{"tool":"read","args":{{"name":"note{i}"}}}}"#)) else { panic!() };
        step = agent.result(c.id, ToolOutput::ok(format!("note{i} says {}", "x".repeat(300))));
    }
    settle(&mut agent, step);
    agent.reply(r#"{"final":"Read six notes; all fine."}"#);
    // A long conversation was summarised on the way; the summary is told in the next request and the new
    // message is in front of the model, not in the summary.
    let mut step = agent.say("What did you find in note2?", "");
    while let Step::Summarize(req) = step {
        assert!(req.system.contains("keep notes on a conversation") && req.prompt.starts_with("A conversation with a person."), "{}", req.prompt);
        assert!(!req.prompt.contains("What did you find in note2?"), "the latest message stays out of the summary");
        step = agent.summary("The person asked for an audit of the notes; six were read and all were fine.");
    }
    let next = ask_of(step);
    assert!(next.prompt.contains("Summary of the earlier conversation:\nA short summary") || next.prompt.contains("six were read"), "{}", next.prompt);
    assert!(next.prompt.contains("What did you find in note2?") && !next.prompt.contains("note0 says"), "{}", next.prompt);
}

#[test]
fn a_conversation_survives_a_restart() {
    let cfg = || Config { require_plan: false, ..talking() };
    let mut agent = Agent::new(cfg(), tools());
    agent.start("Hello", "");
    agent.reply(r#"{"final":"Hi."}"#);
    // Restarted after the agent finished: it comes back finished, and the conversation goes on.
    let mut back = Agent::restore(cfg(), tools(), &agent.snapshot()).unwrap();
    assert!(matches!(back.resume(), Step::Done(_)));
    let req = ask_of(back.say("And now?", "Open: one"));
    in_order(&req.prompt, &["Open: one", "Person: Hello", r#"You: {"final":"Hi."}"#, "Person: And now?"]);
    // Restarted in the middle of a message: the same request comes back.
    let mut mid = Agent::restore(cfg(), tools(), &back.snapshot()).unwrap();
    assert_eq!(ask_of(mid.resume()), req);
    // A snapshot is written in the second version of the format, which needs nothing new for a
    // plain task.
    let plain = Agent::new(Config { require_plan: false, ..trusting() }, tools());
    assert!(plain.snapshot().contains(r#""v":2"#));
    assert!(plain.snapshot().contains(r#""needs":[]"#));
}

#[test]
fn say_at_the_wrong_time_or_without_a_conversation_changes_nothing() {
    // Not a conversation: the agent stays finished.
    let mut task = Agent::new(Config { require_plan: false, ..trusting() }, tools());
    task.start("t", "");
    task.reply(r#"{"final":"done"}"#);
    assert!(matches!(task.say("more", ""), Step::Done(_)));
    // Busy: it returns what the agent is waiting on.
    let mut busy = Agent::new(Config { require_plan: false, ..talking() }, tools());
    let first = ask_of(busy.start("t", ""));
    assert_eq!(ask_of(busy.say("more", "")), first);
    // Before the start it is the start.
    let mut fresh = Agent::new(Config { require_plan: false, ..talking() }, tools());
    let req = ask_of(fresh.say("Hello", "Open: one"));
    assert!(req.prompt.contains("Person: Hello") && req.prompt.contains("Open: one"));
}

#[test]
fn a_skill_is_read_again_once_its_text_has_left_the_history() {
    // While its text is in the history it is "already loaded".
    let mut agent = Agent::new(Config { require_plan: false, ..talking() }, tools()).with_skills(vec![skill("crisp-writing")]);
    agent.start("Write it", "");
    ask_of(agent.reply(r#"{"tool":"use_skill","args":{"name":"crisp-writing"}}"#));
    agent.reply(r#"{"final":"Written."}"#);
    ask_of(agent.say("Again", ""));
    let req = ask_of(agent.reply(r#"{"tool":"use_skill","args":{"name":"crisp-writing"}}"#));
    assert!(req.prompt.contains("already loaded"), "{}", req.prompt);
    // Folded into a summary, its text is gone, so it is read again.
    let cfg = Config { require_plan: false, summarize: true, history_chars: 700, max_calls: 40, ..talking() };
    let mut agent = Agent::new(cfg, tools()).with_skills(vec![skill("crisp-writing")]);
    agent.start("Write it", "");
    let mut step = agent.reply(r#"{"tool":"use_skill","args":{"name":"crisp-writing"}}"#);
    for i in 0..6 {
        settle(&mut agent, step);
        let Step::Run(c) = agent.reply(&format!(r#"{{"tool":"read","args":{{"name":"n{i}"}}}}"#)) else { panic!() };
        step = agent.result(c.id, ToolOutput::ok("x".repeat(300)));
    }
    settle(&mut agent, step);
    agent.reply(r#"{"final":"Done."}"#);
    let step = agent.say("Again", "");
    let req = settle(&mut agent, step);
    assert!(!req.prompt.contains("Rules for crisp-writing"), "the skill's text was folded away: {}", req.prompt);
    let step = agent.reply(r#"{"tool":"use_skill","args":{"name":"crisp-writing"}}"#);
    let req = settle(&mut agent, step);
    assert!(req.prompt.contains("Skill crisp-writing:") && req.prompt.contains("Rules for crisp-writing: be exact."), "{}", req.prompt);
}

#[test]
fn a_specialist_is_not_a_conversation() {
    let crew = vec![Specialist::new("reader", "Looks things up").tools(&["read"])];
    let mut agent = Agent::new(Config { require_plan: false, look_first: true, small_edits: 2, ..talking() }, tools()).with_specialists(crew);
    agent.start("Review note a", "");
    let Step::Run(call) = agent.reply(r#"{"tool":"delegate","args":{"to":"reader","task":"Read note a"}}"#) else { panic!() };
    let (_, Step::Ask(req)) = agent.start_child(&call).unwrap() else { panic!() };
    assert!(req.prompt.starts_with("Task: Read note a"), "{}", req.prompt);
    assert!(req.system.starts_with("You carry out a task one step at a time.") && !req.system.contains("Until the plan is approved"), "{}", req.system);
}

// ---------------------------------------------------------------- the easy way in

struct Chatty {
    replies: Vec<String>,
    asked: Vec<ModelRequest>,
    events: Vec<String>,
}

impl Host for Chatty {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        self.asked.push(req.clone());
        self.replies.pop().ok_or_else(|| "the script ran out".to_string())
    }
    fn run_tool(&mut self, _: &ToolCall) -> ToolOutput {
        ToolOutput::ok("hello")
    }
    fn event(&mut self, e: &Event) {
        self.events.push(format!("{}:{}", e.kind, e.text));
    }
}

#[test]
fn run_and_say_drive_a_conversation_and_report_each_event_once() {
    let mut host = Chatty { replies: vec![r#"{"final":"Goodbye."}"#.into(), r#"{"final":"Hello."}"#.into()], asked: vec![], events: vec![] };
    let mut agent = Agent::new(Config { require_plan: false, ..talking() }, tools());
    let out = run(&mut agent, &mut host, "Say hello", "");
    assert_eq!(out.summary, "Hello.");
    let out = say(&mut agent, &mut host, "Now say goodbye", "");
    assert_eq!((out.stop, out.summary.as_str()), (Stop::Done, "Goodbye."));
    assert!(host.asked[1].prompt.contains("Person: Say hello") && host.asked[1].prompt.contains("Person: Now say goodbye"));
    assert_eq!(host.events.iter().filter(|e| e.starts_with("final:")).count(), 2, "{:?}", host.events);
    assert_eq!(host.events.iter().filter(|e| e.starts_with("stop:")).count(), 2, "{:?}", host.events);
    assert!(host.events.contains(&"say:Now say goodbye".to_string()));
}
