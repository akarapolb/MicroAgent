//! Pictures in tool results: a model that can see them is shown each one right after its result's
//! words, the newest few only, and a line in the words names every picture.

use microagent::{run, Agent, Attachment, Config, Host, Kind, ModelRequest, Part, Placed, Policy, Risk, Step, Tool, ToolCall, ToolOutput};

fn pic(name: &str, data: &str) -> Attachment {
    Attachment { name: name.into(), mime: "image/png".into(), data: data.into() }
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("look", "Draw pages as pictures").arg("page", Kind::Number, "Which page").risk(Risk::Read),
        Tool::new("fix", "Change a page").arg("page", Kind::Number, "Which page").risk(Risk::Write),
    ]
}

/// No plan and no approvals: every reply runs at once.
fn free() -> Config {
    Config { policy: Policy::TRUSTING, require_plan: false, ..Config::default() }
}

fn ask_of(step: Step) -> ModelRequest {
    match step {
        Step::Ask(req) => req,
        other => panic!("wanted a request for the model, got {other:?}"),
    }
}

/// The model's reply asks for one call; the call gives back `out`. Returns the next request.
fn call(agent: &mut Agent, reply: &str, out: ToolOutput) -> ModelRequest {
    let Step::Run(c) = agent.reply(reply) else { panic!("{reply} made no call") };
    ask_of(agent.result(c.id, out))
}

fn look(page: u32) -> String {
    format!(r#"{{"tool":"look","args":{{"page":{page}}}}}"#)
}

/// Where in `prompt` the text `line` ends.
fn end_of(prompt: &str, line: &str) -> usize {
    prompt.find(line).unwrap_or_else(|| panic!("{line:?} is not in:\n{prompt}")) + line.len()
}

#[test]
fn a_picture_goes_to_the_model_right_after_its_results_words() {
    assert_eq!(Config::default().max_pictures, 4);
    let mut agent = Agent::new(free(), tools());
    let first = ask_of(agent.start("Check page 2", ""));
    assert!(first.pictures.is_empty());
    assert_eq!(first.parts(), vec![Part::Text(&first.prompt)]);

    let req = call(&mut agent, &look(2), ToolOutput::ok("Page 2 as it is drawn:").with_pictures(vec![pic("page-2.png", "cGFnZTI=")]));
    let line = "Result: Page 2 as it is drawn:\n[picture: page-2.png]";
    assert_eq!(req.pictures, vec![Placed { at: end_of(&req.prompt, line), picture: pic("page-2.png", "cGFnZTI=") }]);
    let parts = req.parts();
    assert_eq!(parts.len(), 3, "{parts:?}");
    assert!(matches!(parts[0], Part::Text(t) if t.ends_with(line)), "{parts:?}");
    assert_eq!(parts[1], Part::Picture(&req.pictures[0].picture));
    assert!(matches!(parts[2], Part::Text(t) if t.starts_with('\n') && t.ends_with("Reply with the next tool call, or the final.")), "{parts:?}");
    // The whole prompt is still there for a model that reads words only, and the trace names it.
    assert!(req.prompt.contains(line));
    assert!(agent.trace().iter().any(|e| e.kind == "result" && e.text == "Page 2 as it is drawn:\n[picture: page-2.png]"), "{:?}", agent.trace());
}

#[test]
fn the_picture_stays_in_view_while_the_model_works_on() {
    let mut agent = Agent::new(free(), tools());
    agent.start("Check page 2", "");
    call(&mut agent, &look(2), ToolOutput::ok("Page 2:").with_pictures(vec![pic("page-2.png", "cGFnZTI=")]));
    let req = call(&mut agent, r#"{"tool":"fix","args":{"page":2}}"#, ToolOutput::ok("Page 2 changed."));
    let line = "Result: Page 2:\n[picture: page-2.png]";
    assert_eq!(req.pictures, vec![Placed { at: end_of(&req.prompt, line), picture: pic("page-2.png", "cGFnZTI=") }]);
    assert!(req.prompt.ends_with("Result: Page 2 changed.\n\nReply with the next tool call, or the final."), "{}", req.prompt);
}

#[test]
fn several_pictures_of_one_result_come_in_order_each_after_its_line() {
    let mut agent = Agent::new(free(), tools());
    agent.start("Check pages 1 and 2", "");
    let req = call(&mut agent, &look(1), ToolOutput::ok("Pages 1 and 2:").with_pictures(vec![pic("page-1.png", "MQ=="), pic("page-2.png", "Mg==")]));
    let a = end_of(&req.prompt, "Result: Pages 1 and 2:\n[picture: page-1.png]");
    let b = end_of(&req.prompt, "[picture: page-1.png]\n[picture: page-2.png]");
    assert_eq!(req.pictures, vec![Placed { at: a, picture: pic("page-1.png", "MQ==") }, Placed { at: b, picture: pic("page-2.png", "Mg==") }]);
    let parts = req.parts();
    assert!(matches!(parts.as_slice(), [Part::Text(_), Part::Picture(x), Part::Text("\n[picture: page-2.png]"), Part::Picture(y), Part::Text(_)] if x.name == "page-1.png" && y.name == "page-2.png"), "{parts:?}");
}

#[test]
fn only_the_newest_pictures_are_shown_and_kept() {
    let mut agent = Agent::new(Config { max_pictures: 2, ..free() }, tools());
    agent.start("Check every page", "");
    call(&mut agent, &look(1), ToolOutput::ok("Page 1:").with_pictures(vec![pic("page-1.png", "UEFHRTE=")]));
    let req = call(&mut agent, &look(2), ToolOutput::ok("Pages 2 and 3:").with_pictures(vec![pic("page-2.png", "UEFHRTI="), pic("page-3.png", "UEFHRTM=")]));
    let names: Vec<&str> = req.pictures.iter().map(|p| p.picture.name.as_str()).collect();
    assert_eq!(names, vec!["page-2.png", "page-3.png"]);
    assert!(req.prompt.contains("Result: Page 1:\n[picture: page-1.png, no longer shown]"), "{}", req.prompt);
    // The older picture is not carried any more: the snapshot holds only the two shown.
    let snap = agent.snapshot();
    assert!(!snap.contains("UEFHRTE=") && snap.contains("UEFHRTI=") && snap.contains("UEFHRTM="), "{snap}");
}

#[test]
fn pictures_come_back_with_a_snapshot() {
    let mut agent = Agent::new(free(), tools());
    agent.start("Check page 2", "");
    let before = call(&mut agent, &look(2), ToolOutput::ok("Page 2:").with_pictures(vec![pic("page-2.png", "cGFnZTI=")]));
    let snap = agent.snapshot();
    let mut back = Agent::restore(free(), tools(), &snap).unwrap();
    let after = ask_of(back.resume());
    assert_eq!(after, before);
    // The place survives an odd one from elsewhere: a picture placed past its text goes at the end.
    let odd = snap.replace(r#"[7,"page-2.png""#, r#"[999,"page-2.png""#);
    assert_ne!(odd, snap);
    let mut back = Agent::restore(free(), tools(), &odd).unwrap();
    assert_eq!(ask_of(back.resume()), before);
}

#[test]
fn forgetting_the_pictures_leaves_the_lines_that_named_them() {
    let mut agent = Agent::new(free(), tools());
    agent.start("Check page 2", "");
    call(&mut agent, &look(2), ToolOutput::ok("Page 2:").with_pictures(vec![pic("page-2.png", "cGFnZTI=")]));
    agent.forget_pictures();
    let req = ask_of(agent.resume());
    assert!(req.pictures.is_empty());
    assert!(req.prompt.contains("Result: Page 2:\n[picture: page-2.png, no longer shown]"), "{}", req.prompt);
    assert!(!agent.snapshot().contains("cGFnZTI="));
    // A new look brings a picture again.
    let req = call(&mut agent, &look(2), ToolOutput::ok("Page 2 again:").with_pictures(vec![pic("page-2.png", "bmV3")]));
    assert_eq!(req.pictures.len(), 1);
    assert_eq!(req.pictures[0].picture.data, "bmV3");
}

#[test]
fn a_snapshot_without_pictures_keeps_the_lines_only() {
    let mut agent = Agent::new(Config { max_batch: 2, ..free() }, tools());
    agent.start("Check pages 1 to 3", "");
    call(&mut agent, &look(1), ToolOutput::ok("Page 1:").with_pictures(vec![pic("page-1.png", "MQ==")]));
    // One picture in the history, one given in a batch not yet ended.
    let Step::Run(two) = agent.reply(r#"{"tools":[{"tool":"look","args":{"page":2}},{"tool":"look","args":{"page":3}}]}"#) else { panic!() };
    let Step::Run(three) = agent.result(two.id, ToolOutput::ok("Page 2:").with_pictures(vec![pic("page-2.png", "Mg==")])) else { panic!() };
    let full = agent.snapshot();
    assert!(full.contains("MQ==") && full.contains("Mg=="), "{full}");
    let small = agent.snapshot_without_pictures();
    assert!(!small.contains("MQ==") && !small.contains("Mg=="), "{small}");
    assert!(small.contains("page-1.png") && small.contains("page-2.png"), "{small}");
    // The agent itself still has them; one restored from the small snapshot shows them as no longer shown.
    let mut back = Agent::restore(Config { max_batch: 2, ..free() }, tools(), &small).unwrap();
    let req = ask_of(back.result(three.id, ToolOutput::ok("Page 3:").with_pictures(vec![pic("page-3.png", "Mw==")])));
    assert!(req.prompt.contains("Result: Page 1:\n[picture: page-1.png, no longer shown]"), "{}", req.prompt);
    assert!(req.prompt.contains("Page 2:\n[picture: page-2.png, no longer shown]"), "{}", req.prompt);
    let names: Vec<&str> = req.pictures.iter().map(|p| p.picture.name.as_str()).collect();
    assert_eq!(names, vec!["page-3.png"]);
    let req = ask_of(agent.result(three.id, ToolOutput::ok("Page 3:").with_pictures(vec![pic("page-3.png", "Mw==")])));
    assert_eq!(req.pictures.len(), 3);
}

#[test]
fn a_batchs_pictures_each_follow_their_own_calls_result() {
    let mut agent = Agent::new(Config { max_batch: 2, ..free() }, tools());
    agent.start("Check pages 1 and 2", "");
    let Step::Run(one) = agent.reply(r#"{"tools":[{"tool":"look","args":{"page":1}},{"tool":"look","args":{"page":2}}]}"#) else { panic!() };
    let Step::Run(two) = agent.result(one.id, ToolOutput::ok("Page 1:").with_pictures(vec![pic("page-1.png", "MQ==")])) else { panic!() };
    // A snapshot in the middle of the batch keeps the picture already given.
    let mid = agent.snapshot();
    assert!(mid.contains("MQ=="), "{mid}");
    let mut agent = Agent::restore(Config { max_batch: 2, ..free() }, tools(), &mid).unwrap();
    let req = ask_of(agent.result(two.id, ToolOutput::ok("Page 2:").with_pictures(vec![pic("page-2.png", "Mg==")])));
    let a = end_of(&req.prompt, "1. look {\"page\":1}\nPage 1:\n[picture: page-1.png]");
    let b = end_of(&req.prompt, "2. look {\"page\":2}\nPage 2:\n[picture: page-2.png]");
    assert_eq!(req.pictures, vec![Placed { at: a, picture: pic("page-1.png", "MQ==") }, Placed { at: b, picture: pic("page-2.png", "Mg==") }]);
}

#[test]
fn a_summary_gets_no_pictures_and_what_it_folds_is_gone() {
    let cfg = Config { summarize: true, history_chars: 300, max_calls: 20, ..free() };
    let mut agent = Agent::new(cfg, tools());
    agent.start("Fix every page", "");
    call(&mut agent, &look(1), ToolOutput::ok("Page 1:").with_pictures(vec![pic("page-1.png", "MQ==")]));
    let long = "Changed. ".repeat(12);
    let mut step = agent.reply(r#"{"tool":"fix","args":{"page":1}}"#);
    let mut fixes = 0;
    let summary = loop {
        match step {
            Step::Run(c) => step = agent.result(c.id, ToolOutput::ok(long.clone())),
            Step::Ask(_) if fixes < 6 => {
                fixes += 1;
                step = agent.reply(r#"{"tool":"fix","args":{"page":1}}"#);
            }
            Step::Summarize(req) => break req,
            other => panic!("wanted a summary request, got {other:?}"),
        }
    };
    assert!(summary.pictures.is_empty());
    assert!(summary.prompt.contains("Result: Page 1:\n[picture: page-1.png, no longer shown]"), "{}", summary.prompt);
    let next = ask_of(agent.summary("Page 1 was looked at and fixed."));
    assert!(next.pictures.is_empty() && !next.prompt.contains("page-1.png"), "{}", next.prompt);
    assert!(!agent.snapshot().contains("MQ=="));
}

#[test]
fn a_picture_whose_result_left_the_history_is_not_sent() {
    let mut agent = Agent::new(Config { history_chars: 200, max_calls: 20, ..free() }, tools());
    agent.start("Fix page 1", "");
    call(&mut agent, &look(1), ToolOutput::ok("Page 1:").with_pictures(vec![pic("page-1.png", "MQ==")]));
    let mut req = call(&mut agent, r#"{"tool":"fix","args":{"page":1}}"#, ToolOutput::ok("Changed. ".repeat(10)));
    for _ in 0..2 {
        req = call(&mut agent, r#"{"tool":"fix","args":{"page":1}}"#, ToolOutput::ok("Changed. ".repeat(10)));
    }
    assert!(req.prompt.contains("(earlier steps left out)") && !req.prompt.contains("page-1.png"), "{}", req.prompt);
    assert!(req.pictures.is_empty());
}

#[test]
fn with_no_pictures_allowed_only_the_lines_are_left() {
    let mut agent = Agent::new(Config { max_pictures: 0, ..free() }, tools());
    agent.start("Check page 2", "");
    let req = call(&mut agent, &look(2), ToolOutput::ok("Page 2:").with_pictures(vec![pic("page-2.png", "cGFnZTI=")]));
    assert!(req.pictures.is_empty());
    assert!(req.prompt.contains("[picture: page-2.png, no longer shown]"), "{}", req.prompt);
    assert!(!agent.snapshot().contains("cGFnZTI="));
}

#[test]
fn parts_leave_out_empty_text_between_and_after_pictures() {
    let (x, y) = (pic("x.png", "eA=="), pic("y.png", "eQ=="));
    let req = ModelRequest {
        system: String::new(),
        prompt: "ab".into(),
        max_tokens: 10,
        attachments: Vec::new(),
        pictures: vec![Placed { at: 1, picture: x.clone() }, Placed { at: 1, picture: y.clone() }],
        ..ModelRequest::default()
    };
    assert_eq!(req.parts(), vec![Part::Text("a"), Part::Picture(&x), Part::Picture(&y), Part::Text("b")]);
    let at_end = ModelRequest { pictures: vec![Placed { at: 2, picture: x.clone() }], ..req.clone() };
    assert_eq!(at_end.parts(), vec![Part::Text("ab"), Part::Picture(&x)]);
    // A place inside a character is skipped rather than cutting it.
    let thai = ModelRequest { prompt: "ภาพ".into(), pictures: vec![Placed { at: 1, picture: x.clone() }], ..req };
    assert_eq!(thai.parts(), vec![Part::Text("ภาพ")]);
}

/// A host whose tool draws a page and whose model remembers what it was sent.
struct Drawer {
    sent: Vec<ModelRequest>,
    replies: Vec<&'static str>,
}

impl Host for Drawer {
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> {
        self.sent.push(req.clone());
        Ok(self.replies.remove(0).into())
    }
    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
        let page = call.args["page"].as_i64().unwrap_or(0);
        ToolOutput::ok(format!("Page {page} as drawn:")).with_pictures(vec![pic(&format!("page-{page}.png"), "ZHJhd24=")])
    }
}

#[test]
fn a_host_gets_the_picture_its_tool_drew_in_the_next_request() {
    let mut host = Drawer { sent: Vec::new(), replies: vec![r#"{"tool":"look","args":{"page":3}}"#, r#"{"final":"Page 3 looks right."}"#] };
    let mut agent = Agent::new(free(), tools());
    let outcome = run(&mut agent, &mut host, "Check page 3", "");
    assert_eq!(outcome.summary, "Page 3 looks right.");
    assert!(host.sent[0].pictures.is_empty());
    let shown = &host.sent[1];
    assert_eq!(shown.pictures.len(), 1);
    assert_eq!(shown.pictures[0].picture, pic("page-3.png", "ZHJhd24="));
    assert!(shown.prompt[..shown.pictures[0].at].ends_with("Page 3 as drawn:\n[picture: page-3.png]"), "{}", shown.prompt);
}
