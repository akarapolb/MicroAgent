//! Build part 10.7: the Toolbox. A tool with no code is found at the start.

mod common;

use common::shop::Browser;
use microagent::{run, Agent, AgentError, Config, Host, Kind, ModelRequest, Risk, Rules, Tool, ToolCall, ToolOutput, Toolbox, REMEMBER};
use serde_json::json;

struct App {
    notes: Vec<String>,
}

fn toolbox() -> Toolbox<App> {
    let mut t: Toolbox<App> = Toolbox::new();
    t.add(Tool::new("add_note", "Add a note").arg("text", Kind::Text, "The note").risk(Risk::Write), |app: &mut App, call: &ToolCall| {
        app.notes.push(call.args["text"].as_str().unwrap_or("").to_owned());
        ToolOutput::ok("Added.")
    })
    .unwrap()
    .add(Tool::new("count_notes", "Count the notes"), |app: &mut App, _| ToolOutput::ok(app.notes.len().to_string()))
    .unwrap();
    t
}

#[test]
fn a_tool_with_no_code_is_found_at_the_start() {
    let tools = toolbox();
    // The host also describes a tool it forgot to write code for.
    let mut list = tools.list();
    list.push(Tool::new("send_report", "Send the weekly report").risk(Risk::Outside));
    let agent = Agent::new(Config::default(), list).with_memory(vec![]).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap();
    // Found before any model call; the agent's own tools and the browser's are not counted.
    assert_eq!(agent.tools_without_code(&tools.names()), vec!["send_report"]);
    // A host in another language passes the names it can run.
    assert!(agent.tools_without_code(&["add_note", "count_notes", "send_report"]).is_empty());
}

#[test]
fn names_are_checked_and_calls_run_only_through_the_agent() {
    let mut t = toolbox();
    assert_eq!(t.add(Tool::new("add_note", "again"), |_, _| ToolOutput::ok("")).unwrap_err(), AgentError::DuplicateTool("add_note".into()));
    assert!(t.add(Tool::new(REMEMBER, "mine"), |_, _| ToolOutput::ok("")).is_err());
    let mut app = App { notes: vec![] };
    assert!(!t.run(&mut app, &ToolCall::new("nothing", json!({}))).ok);

    // Driven by the built-in runner: the code runs for the calls the agent hands over, after the
    // person's yes where the policy asks for one.
    struct Host_ {
        tools: Toolbox<App>,
        app: App,
        replies: Vec<&'static str>,
        asked: u32,
    }
    impl Host for Host_ {
        fn ask_model(&mut self, _: &ModelRequest) -> Result<String, String> {
            Ok(self.replies.remove(0).to_owned())
        }
        fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
            self.tools.run(&mut self.app, call)
        }
        fn approve_call(&mut self, _: &ToolCall) -> bool {
            self.asked += 1;
            true
        }
    }
    let tools = toolbox();
    let mut agent = Agent::new(Config { require_plan: false, ..Config::default() }, tools.list());
    let mut host = Host_ { tools, app: App { notes: vec![] }, replies: vec![r#"{"tool":"add_note","args":{"text":"milk"}}"#, r#"{"tool":"count_notes","args":{}}"#, r#"{"final":"1 note"}"#], asked: 0 };
    let out = run(&mut agent, &mut host, "Note milk", "");
    assert_eq!(out.summary, "1 note");
    assert_eq!(host.app.notes, vec!["milk"]);
    assert_eq!(host.asked, 1, "making a note asked first, as the policy says");
}
