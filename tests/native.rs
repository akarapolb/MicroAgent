//! The model layer, step 6.2: native tool calls, with the provider's own ids and blocks kept.
//! Each test reads a reply in a provider's own form (tests/fixtures/replies) and checks that its
//! ids and blocks go back to the model as they came.

use microagent::{Agent, Block, Config, Kind, ModelRequest, Policy, Reply, Risk, Role, Step, Tool, ToolOutput, Usage};
use serde_json::{json, Value};

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/replies/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("look", "Draw a page").arg("page", Kind::Number, "Which page").risk(Risk::Read),
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
    ]
}

fn agent(batch: usize) -> Agent {
    Agent::new(Config { policy: Policy::TRUSTING, require_plan: false, messages: true, max_batch: batch, ..Config::default() }, tools())
}

fn ask_of(step: Step) -> ModelRequest {
    match step {
        Step::Ask(r) => r,
        other => panic!("wanted a request, got {other:?}"),
    }
}

/// Starts a task, gives the reply, runs its one call; returns the call's id as the history keeps it
/// and the next request.
fn one_call(reply: Reply) -> ModelRequest {
    let mut a = agent(1);
    let _ = a.start("Look at page 3", "");
    let Step::Run(c) = a.reply_with(reply) else { panic!("no call") };
    assert_eq!((c.name.as_str(), &c.args), ("look", &json!({"page": 3})));
    ask_of(a.result(c.id, ToolOutput::ok("Prices: tea 3, cake 5")))
}

/// The last assistant message and the tool result after it.
fn last_pair(r: &ModelRequest) -> (&microagent::Message, &microagent::Message) {
    let n = r.messages.len();
    (&r.messages[n - 2], &r.messages[n - 1])
}

#[test]
fn openai_ids_and_its_own_message_go_back_as_they_came() {
    let v = fixture("openai_tool_call");
    let reply = Reply::from_openai(&v).unwrap();
    assert_eq!(reply.usage, Some(Usage { input: 1117, cached: 1024, output: 46 }));
    let r = one_call(reply);
    let (said, result) = last_pair(&r);
    assert_eq!(said.role, Role::Assistant);
    assert_eq!(said.calls()[0].id, "call_q8sTbW0zUyN5aWqKfXgIc1Rz");
    assert_eq!(result.role, Role::Tool);
    assert_eq!(result.call_id, "call_q8sTbW0zUyN5aWqKfXgIc1Rz");
    assert_eq!(result.text(), "Prices: tea 3, cake 5");

    let body = r.openai_body("gpt-4o");
    let msgs = body["messages"].as_array().unwrap();
    let n = msgs.len();
    assert_eq!(msgs[n - 2], v["choices"][0]["message"], "the provider's own message goes back unchanged");
    assert_eq!(msgs[n - 1], json!({"role": "tool", "tool_call_id": "call_q8sTbW0zUyN5aWqKfXgIc1Rz", "content": "Prices: tea 3, cake 5"}));
    // The old prompt still reads as a text reply would.
    assert!(r.prompt.contains(r#"You: {"args":{"page":3},"tool":"look"}"#) || r.prompt.contains(r#"You: {"tool":"look","args":{"page":3}}"#), "{}", r.prompt);
}

#[test]
fn anthropic_thinking_and_signature_are_kept() {
    let v = fixture("anthropic_tool_use");
    let reply = Reply::from_anthropic(&v).unwrap();
    assert_eq!(reply.text, "I'll look at page 3.");
    assert_eq!(reply.usage, Some(Usage { input: 87 + 1536, cached: 1536, output: 112 }));
    let r = one_call(reply);
    let (said, result) = last_pair(&r);
    assert_eq!(said.text(), "I'll look at page 3.");
    assert_eq!(result.call_id, "toolu_01A09q90qw90lq917835lq9");

    let body = r.anthropic_body("claude-sonnet-4-5");
    let msgs = body["messages"].as_array().unwrap();
    let n = msgs.len();
    let sent = &msgs[n - 2];
    assert_eq!(sent["role"], "assistant");
    assert_eq!(sent["content"], v["content"], "thinking, signature and tool_use go back as they came");
    let back = &msgs[n - 1];
    assert_eq!(back["role"], "user");
    assert_eq!(back["content"][0]["type"], "tool_result");
    assert_eq!(back["content"][0]["tool_use_id"], "toolu_01A09q90qw90lq917835lq9");
    // The end of the conversation is marked for the cache, and so are the instructions.
    assert_eq!(back["content"][0]["cache_control"], json!({"type": "ephemeral"}));
    assert_eq!(body["system"][0]["cache_control"], json!({"type": "ephemeral"}));
}

#[test]
fn gemini_calls_without_an_id_get_one_and_keep_their_signature() {
    let v = fixture("gemini_function_call");
    let reply = Reply::from_gemini(&v).unwrap();
    assert_eq!(reply.usage, Some(Usage { input: 1290, cached: 1024, output: 18 + 94 }));
    assert_eq!(reply.calls[0].id, "");
    let r = one_call(reply);
    let (said, result) = last_pair(&r);
    assert_eq!(said.calls()[0].id, "call_1");
    assert_eq!(result.call_id, "call_1");
    assert_eq!(said.from, "gemini");
    assert_eq!(said.raw["parts"][0]["thoughtSignature"], v["candidates"][0]["content"]["parts"][0]["thoughtSignature"]);
}

#[test]
fn a_qwen_reply_through_vllm_keeps_its_reasoning_for_the_server() {
    let v = fixture("vllm_qwen_tool_call");
    let reply = Reply::from_openai(&v).unwrap();
    assert_eq!(reply.text, "");
    let r = one_call(reply);
    let (said, result) = last_pair(&r);
    assert!(said.text().is_empty());
    assert_eq!(result.call_id, "chatcmpl-tool-5c1e0b8f2a7d4e39");
    let body = r.openai_body("qwen-3.8-27b");
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[msgs.len() - 2]["reasoning_content"], "The user wants page 3, so I will call look.");
}

#[test]
fn parallel_calls_each_get_their_own_result() {
    let v = fixture("openai_parallel");
    let mut a = agent(2);
    let _ = a.start("Read notes a and b", "");
    let Step::Run(c1) = a.reply_with(Reply::from_openai(&v).unwrap()) else { panic!() };
    let Step::Run(c2) = a.result(c1.id, ToolOutput::ok("note a says hi")) else { panic!() };
    let r = ask_of(a.result(c2.id, ToolOutput::ok("note b says bye")));
    let n = r.messages.len();
    assert_eq!(r.messages[n - 3].calls().len(), 2);
    assert_eq!((r.messages[n - 2].call_id.as_str(), r.messages[n - 2].text().as_str()), ("call_7NcN1pQe2sXyW6hT0bLk9fZa", "note a says hi"));
    assert_eq!((r.messages[n - 1].call_id.as_str(), r.messages[n - 1].text().as_str()), ("call_Vd3mR8uJq5HiE1oPz4wYtGkc", "note b says bye"));
    let body = r.openai_body("gpt-4.1");
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[msgs.len() - 2]["role"], "tool");
    assert_eq!(msgs[msgs.len() - 1]["tool_call_id"], "call_Vd3mR8uJq5HiE1oPz4wYtGkc");
}

#[test]
fn a_final_in_plain_words_after_native_calls() {
    let mut a = agent(1);
    let _ = a.start("Look at page 3", "");
    let Step::Run(c) = a.reply_with(Reply::from_anthropic(&fixture("anthropic_tool_use")).unwrap()) else { panic!() };
    let _ = a.result(c.id, ToolOutput::ok("Prices"));
    // A text-form final still works after native calls.
    let Step::Done(o) = a.reply(r#"{"final":"Looked at page 3."}"#) else { panic!() };
    assert_eq!(o.summary, "Looked at page 3.");
}

#[test]
fn a_tool_s_pictures_follow_its_result() {
    let mut a = agent(1);
    let _ = a.start("Look at page 3", "");
    let Step::Run(c) = a.reply_with(Reply::from_openai(&fixture("openai_tool_call")).unwrap()) else { panic!() };
    let pic = microagent::Attachment { name: "p3.png".into(), mime: "image/png".into(), data: "iVBORw0KGgo=".into() };
    let r = ask_of(a.result(c.id, ToolOutput::ok("page 3").with_pictures(vec![pic])));
    let (_, result) = last_pair(&r);
    assert!(result.content.iter().any(|b| matches!(b, Block::File(f) if f.name == "p3.png")));
    let body = r.openai_body("gpt-4o");
    let msgs = body["messages"].as_array().unwrap();
    let n = msgs.len();
    assert_eq!(msgs[n - 2]["role"], "tool");
    assert_eq!(msgs[n - 1]["role"], "user");
    assert_eq!(msgs[n - 1]["content"][0]["image_url"]["url"], "data:image/png;base64,iVBORw0KGgo=");
}

#[test]
fn ids_survive_a_snapshot_in_the_middle_of_a_call() {
    let mut a = agent(1);
    let _ = a.start("Look at page 3", "");
    let Step::Run(c) = a.reply_with(Reply::from_anthropic(&fixture("anthropic_tool_use")).unwrap()) else { panic!() };
    let cfg = Config { policy: Policy::TRUSTING, require_plan: false, messages: true, ..Config::default() };
    let mut b = Agent::restore(cfg.clone(), tools(), &a.snapshot()).unwrap();
    let r = ask_of(b.result(c.id, ToolOutput::ok("Prices")));
    assert_eq!(last_pair(&r).1.call_id, "toolu_01A09q90qw90lq917835lq9");
    // And once more, after the call.
    let mut d = Agent::restore(cfg, tools(), &b.snapshot()).unwrap();
    assert_eq!(ask_of(d.resume()), r);
}

#[test]
fn arguments_that_are_not_json_are_sent_back_to_the_model() {
    let v = json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [{"id": "call_x", "type": "function", "function": {"name": "look", "arguments": "{\"page\": 3"}}]}}]});
    let mut a = agent(1);
    let _ = a.start("Look at page 3", "");
    let r = ask_of(a.reply_with(Reply::from_openai(&v).unwrap()));
    assert!(r.messages.last().unwrap().text().contains("could not be used"), "{:#?}", r.messages);
}

#[test]
fn the_json_form_carries_messages_and_native_calls() {
    let mut a = agent(1);
    let step = a.start("Look at page 3", "");
    let ask: Value = serde_json::from_str(&a.step_json(&step)).unwrap();
    assert_eq!(ask["messages"][0]["role"], "system");
    assert_eq!(ask["stable"], 2);
    let step = a.apply_json(r#"{"do":"reply","text":"","calls":[{"id":"call_9","name":"look","args":{"page":3}}],"usage":{"input":10,"cached":0,"output":2}}"#).unwrap();
    let Step::Run(c) = step else { panic!("{step:?}") };
    let next = a.result(c.id, ToolOutput::ok("Prices"));
    let ask: Value = serde_json::from_str(&a.step_json(&next)).unwrap();
    let msgs = ask["messages"].as_array().unwrap();
    assert_eq!(msgs[msgs.len() - 2]["content"][0], json!({"type": "call", "id": "call_9", "name": "look", "args": {"page": 3}}));
    assert_eq!(msgs[msgs.len() - 1]["call_id"], "call_9");
    // A host that did not ask sees no new fields.
    let mut old = Agent::new(Config { require_plan: false, ..Config::default() }, tools());
    let step = old.start("t", "");
    let ask: Value = serde_json::from_str(&old.step_json(&step)).unwrap();
    assert!(ask.get("messages").is_none() && ask.get("tools").is_none());
}
