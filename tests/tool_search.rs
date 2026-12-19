//! Build part 10.5: finding tools when needed. 50 tools, with only a few shown.

use microagent::{Agent, Config, Kind, NativeProtocol, Risk, Step, Tool, ToolOutput, FIND_TOOL};
use serde_json::json;

const JOBS: [&str; 10] = ["weather", "invoice", "calendar", "contact", "stock", "flight", "hotel", "payroll", "ticket", "recipe"];

/// 50 tools: five for each of ten jobs.
fn fifty() -> Vec<Tool> {
    let mut out = Vec::new();
    for job in JOBS {
        for verb in ["find", "add", "change", "list", "remove"] {
            let risk = if verb == "find" || verb == "list" { Risk::Read } else { Risk::Write };
            out.push(Tool::new(&format!("{job}_{verb}"), &format!("The {job} tool that can {verb}: long words about {job}s that cost tokens in every request")).arg("what", Kind::Text, &format!("Which {job}")).risk(risk));
        }
    }
    out
}

fn agent(cfg: Config) -> Agent {
    Agent::new(Config { require_plan: false, ..cfg }, fifty()).with_tool_search(8, &["weather_find"])
}

#[test]
fn fifty_tools_with_only_a_few_shown() {
    let mut a = agent(Config::default());
    let Step::Ask(first) = a.start("Find invoice 42", "") else { panic!() };
    // The pinned tool and find_tool in full; the other 49 by name only.
    assert!(first.system.contains("The weather tool that can find"));
    assert!(first.system.contains(FIND_TOOL));
    assert!(!first.system.contains("The invoice tool that can find"));
    assert!(first.system.contains("invoice_find") && first.system.contains("recipe_remove"));
    // Calling a tool before finding it is sent back.
    let Step::Ask(r) = a.reply(r#"{"tool":"invoice_find","args":{"what":"42"}}"#) else { panic!() };
    assert!(r.prompt.contains("invoice_find is not in your list yet: find it with find_tool first"), "{}", r.prompt);
    // Finding gives the best matches in full, without counting as a call.
    let Step::Ask(r) = a.reply(r#"{"tool":"find_tool","args":{"query":"find an invoice"}}"#) else { panic!() };
    assert!(r.prompt.contains("Found 5; they are in your list now"));
    assert!(r.prompt.contains("The invoice tool that can find"));
    assert!(r.system.contains("The invoice tool that can find"), "a found tool joins the list");
    assert_eq!(a.calls(), 0);
    assert!(a.trace().iter().any(|e| e.kind == "found" && e.text.starts_with("find an invoice: invoice_find")));
    // Now it runs, through the same policy as any tool.
    let Step::Run(c) = a.reply(r#"{"tool":"invoice_find","args":{"what":"42"}}"#) else { panic!() };
    assert_eq!(c.name, "invoice_find");
    assert!(!c.ask);
    let Step::Ask(_) = a.result(c.id, ToolOutput::ok("Invoice 42: 1,000 THB")) else { panic!() };
    // A snapshot keeps what was found.
    let back = Agent::restore(Config { require_plan: false, ..Config::default() }, fifty(), &a.snapshot()).unwrap().with_tool_search(8, &["weather_find"]);
    let mut back = back;
    let Step::Ask(r) = back.resume() else { panic!() };
    assert!(r.system.contains("The invoice tool that can find"));
}

#[test]
fn native_tools_carry_only_the_shown_ones() {
    let mut a = agent(Config::default()).with_protocol(NativeProtocol);
    let Step::Ask(r) = a.start("Find invoice 42", "") else { panic!() };
    let names: Vec<&str> = r.tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["weather_find", FIND_TOOL]);
    let all: usize = fifty().iter().map(|t| t.schema().to_string().len()).sum();
    let shown: usize = r.tools.iter().map(|t| t.to_string().len()).sum();
    assert!(shown * 10 < all, "{shown} of {all}");
}

#[test]
fn with_few_tools_nothing_changes() {
    let tools: Vec<Tool> = fifty().into_iter().take(8).collect();
    let mut a = Agent::new(Config { require_plan: false, ..Config::default() }, tools.clone()).with_tool_search(8, &[]);
    let mut b = Agent::new(Config { require_plan: false, ..Config::default() }, tools);
    let (Step::Ask(x), Step::Ask(y)) = (a.start("t", ""), b.start("t", "")) else { panic!() };
    assert_eq!(x.system, y.system);
    let Step::Ask(r) = a.reply(&json!({"tool": FIND_TOOL, "args": {"query": "x"}}).to_string()) else { panic!() };
    assert!(r.prompt.contains("there is no tool called find_tool"));
}
