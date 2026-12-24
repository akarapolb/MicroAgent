//! Edge cases for 1.0: hostile or broken input from the model, the host and a saved snapshot.
//! None of these may panic, hang or let a risky call through; each ends in a named stop.

use microagent::{Agent, Answer, Config, Kind, Policy, Risk, Step, Stop, Tool, ToolCall, ToolOutput, Veil};
use serde_json::json;

fn tools() -> Vec<Tool> {
    vec![
        Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read),
        Tool::new("save", "Save a note").arg("name", Kind::Text, "Which note").arg("text", Kind::Text, "The text").risk(Risk::Write),
        Tool::new("send", "Send a message").arg("to", Kind::Text, "Who gets it").risk(Risk::Outside),
    ]
}

fn open_cfg() -> Config {
    Config { policy: Policy::TRUSTING, require_plan: false, ..Config::default() }
}

fn agent() -> Agent {
    Agent::new(open_cfg(), tools())
}

/// Feeds the replies in order; every tool succeeds. Returns the end and the calls that ran.
fn play(a: &mut Agent, task: &str, replies: &[&str]) -> (microagent::Outcome, Vec<ToolCall>) {
    let mut ran = Vec::new();
    let mut next = replies.iter();
    let mut step = a.start(task, "");
    for _ in 0..200 {
        step = match step {
            Step::Ask(_) => match next.next() {
                Some(r) => a.reply(r),
                None => a.fail("out of script"),
            },
            Step::Run(c) => {
                ran.push(c.clone());
                a.result(c.id, ToolOutput::ok("done"))
            }
            Step::Done(o) => return (o, ran),
            other => panic!("unexpected step {other:?}"),
        };
    }
    panic!("the agent did not stop")
}

// ---- what the model says -------------------------------------------------------------------

#[test]
fn replies_that_are_not_usable_end_in_a_failure_not_a_panic() {
    for junk in ["", "   ", "null", "[]", "42", "\"just text\"", "{", "{\"tool\":", "}{", "\u{0}\u{0}", "{\"final\":42}", "{\"tool\":\"\"}", "{\"tool\":null}"] {
        let mut a = agent();
        let junk3 = [junk, junk, junk, junk, junk, junk];
        let (o, ran) = play(&mut a, "Read my note", &junk3);
        assert!(ran.is_empty(), "{junk:?} ran a tool");
        assert!(matches!(o.stop, Stop::Failed(_) | Stop::Done), "{junk:?} ended as {:?}", o.stop);
    }
}

#[test]
fn a_reply_in_a_code_fence_or_with_chatter_around_it_is_still_read() {
    let (o, _) = play(&mut agent(), "Say hi", &["```json\n{\"final\":\"hi\"}\n```"]);
    assert_eq!(o.summary, "hi");
    let (o, _) = play(&mut agent(), "Say hi", &["Sure! Here it is: {\"final\":\"hi\"} Hope that helps."]);
    assert_eq!(o.summary, "hi");
}

#[test]
fn braces_inside_strings_do_not_confuse_the_reader() {
    let (o, _) = play(&mut agent(), "Say it", &[r#"{"final":"use {curly} and } and { freely"}"#]);
    assert_eq!(o.summary, "use {curly} and } and { freely");
}

#[test]
fn a_tool_that_does_not_exist_is_not_run() {
    let (o, ran) = play(&mut agent(), "Do it", &[r#"{"tool":"format_disk","args":{}}"#, r#"{"final":"could not"}"#]);
    assert!(ran.is_empty());
    assert!(matches!(o.stop, Stop::Done | Stop::Failed(_)));
}

#[test]
fn missing_and_wrong_typed_arguments_do_not_reach_the_tool_as_valid() {
    let (_, ran) = play(
        &mut agent(),
        "Read it",
        &[r#"{"tool":"read","args":{}}"#, r#"{"tool":"read","args":{"name":42}}"#, r#"{"tool":"read","args":{"name":["a"]}}"#, r#"{"final":"gave up"}"#],
    );
    for c in &ran {
        assert!(c.args["name"].is_string(), "a call ran with args {}", c.args);
    }
}

#[test]
fn a_model_that_never_finishes_stops_at_the_call_limit() {
    let mut a = Agent::new(Config { max_calls: 3, ..open_cfg() }, tools());
    let loop_forever: Vec<String> = (0..50).map(|n| format!(r#"{{"tool":"read","args":{{"name":"n{n}"}}}}"#)).collect();
    let refs: Vec<&str> = loop_forever.iter().map(String::as_str).collect();
    let (o, ran) = play(&mut a, "Read everything", &refs);
    assert!(ran.len() <= 3, "{} calls ran", ran.len());
    assert!(matches!(o.stop, Stop::CallLimit | Stop::Done), "{:?}", o.stop);
}

#[test]
fn the_same_failing_call_repeated_does_not_run_forever() {
    let mut a = agent();
    let mut step = a.start("Read n1", "");
    for i in 0..100 {
        step = match step {
            Step::Ask(_) => a.reply(r#"{"tool":"read","args":{"name":"n1"}}"#),
            Step::Run(c) => a.result(c.id, ToolOutput::error("no such note")),
            Step::Done(_) => return,
            other => panic!("unexpected {other:?} at {i}"),
        };
    }
    panic!("a failing call repeated 100 times without an end");
}

#[test]
fn a_huge_or_odd_task_text_is_accepted() {
    for task in ["", " ", "สรุปไฟล์ให้หน่อย 🙂", &"x".repeat(200_000), "line1\nline2\r\n\ttabbed", "\"quotes\" and \\backslashes\\ and {braces}"] {
        let (o, _) = play(&mut agent(), task, &[r#"{"final":"ok"}"#]);
        assert!(matches!(o.stop, Stop::Done | Stop::Failed(_)), "{:?}", o.stop);
    }
}

// ---- the gate ------------------------------------------------------------------------------

#[test]
fn a_call_that_sends_or_writes_always_asks_under_the_default_policy() {
    for (reply, risk) in [(r#"{"tool":"send","args":{"to":"a@b.c"}}"#, Risk::Outside), (r#"{"tool":"save","args":{"name":"n","text":"t"}}"#, Risk::Write)] {
        let mut a = Agent::new(Config { require_plan: false, ..Config::default() }, tools());
        let mut step = a.start("Do it", "");
        loop {
            step = match step {
                Step::Ask(_) => a.reply(reply),
                Step::Run(c) => {
                    assert!(c.ask, "{risk:?} call would run without asking");
                    break;
                }
                other => panic!("unexpected {other:?}"),
            };
        }
    }
}

#[test]
fn a_no_from_the_person_means_the_tool_is_not_run_and_the_task_goes_on() {
    let mut a = Agent::new(Config { require_plan: false, ..Config::default() }, tools());
    let mut step = a.start("Send it", "");
    let mut sent = 0;
    for _ in 0..30 {
        step = match step {
            Step::Ask(_) if sent == 0 => a.reply(r#"{"tool":"send","args":{"to":"a@b.c"}}"#),
            Step::Ask(_) => a.reply(r#"{"final":"The person said no, so nothing was sent."}"#),
            Step::Run(c) if c.ask => {
                sent += 1;
                a.result(c.id, ToolOutput::declined())
            }
            Step::Run(c) => panic!("ran {} without asking", c.name),
            Step::Done(o) => {
                assert!(matches!(o.stop, Stop::Done));
                return;
            }
            other => panic!("unexpected {other:?}"),
        };
    }
    panic!("did not end");
}

#[test]
fn a_declined_plan_ends_the_task_with_nothing_run() {
    let mut a = Agent::new(Config { policy: Policy::TRUSTING, ..Config::default() }, tools());
    let mut step = a.start("Read two notes", "");
    for _ in 0..10 {
        step = match step {
            Step::Ask(_) => a.reply(r#"{"plan":["read one","read two"]}"#),
            Step::Plan(_) => a.approve_plan(false),
            Step::Done(o) => {
                assert!(matches!(o.stop, Stop::Declined), "{:?}", o.stop);
                assert_eq!(o.calls, 0);
                return;
            }
            other => panic!("unexpected {other:?}"),
        };
    }
    panic!("did not end");
}

#[test]
fn an_unknown_answer_id_or_a_late_result_does_not_panic() {
    let mut a = agent();
    let _ = a.start("Read it", "");
    let _ = a.result(9999, ToolOutput::ok("nobody asked"));
    let _ = a.decide(9999, Answer::Once);
    let _ = a.facts(9999, Ok(json!({})));
    let _ = a.answer("nobody asked a question");
    let _ = a.stop();
    let s = a.stop();
    assert!(matches!(s, Step::Done(_)));
}

// ---- saved tasks ---------------------------------------------------------------------------

#[test]
fn a_broken_snapshot_is_refused_not_crashed_on() {
    let huge = "[".repeat(100_000);
    for bad in ["", "{}", "null", "[]", "42", "not json", "{\"version\":", "{\"version\":999999}", "{\"version\":-1}", &huge, "\u{feff}{}"] {
        let r = Agent::restore(open_cfg(), tools(), bad);
        assert!(r.is_err(), "{:?} was accepted", &bad[..bad.len().min(30)]);
    }
}

#[test]
fn a_task_saved_halfway_resumes_where_it_was_and_twice() {
    let mut a = agent();
    let mut step = a.start("Read two notes", "");
    // go until the first tool is about to run
    let call = loop {
        step = match step {
            Step::Ask(_) => a.reply(r#"{"tool":"read","args":{"name":"one"}}"#),
            Step::Run(c) => break c,
            other => panic!("unexpected {other:?}"),
        };
    };
    let snap = a.snapshot();
    for _ in 0..2 {
        let mut b = Agent::restore(open_cfg(), tools(), &snap).expect("restores");
        assert_eq!(b.snapshot(), snap, "a restore changed the saved task");
        let mut step = b.resume();
        let mut finished = false;
        for _ in 0..20 {
            step = match step {
                Step::Ask(_) => b.reply(r#"{"final":"read it"}"#),
                Step::Run(c) => b.result(c.id, ToolOutput::ok("text")),
                Step::Done(o) => {
                    assert_eq!(o.summary, "read it");
                    finished = true;
                    break;
                }
                other => panic!("unexpected {other:?}"),
            };
        }
        assert!(finished);
    }
    assert_eq!(call.name, "read");
}

#[test]
fn a_snapshot_cut_short_is_refused() {
    let mut a = agent();
    let _ = a.start("Read it", "");
    let snap = a.snapshot();
    for cut in [1, snap.len() / 4, snap.len() / 2, snap.len() - 1] {
        let mut end = cut;
        while !snap.is_char_boundary(end) {
            end -= 1;
        }
        assert!(Agent::restore(open_cfg(), tools(), &snap[..end]).is_err(), "cut at {end} was accepted");
    }
}

#[test]
fn a_snapshot_made_with_other_tools_does_not_let_an_unknown_tool_run() {
    let mut a = agent();
    let mut step = a.start("Save it", "");
    loop {
        step = match step {
            Step::Ask(_) => a.reply(r#"{"tool":"save","args":{"name":"n","text":"t"}}"#),
            Step::Run(_) => break,
            other => panic!("unexpected {other:?}"),
        };
    }
    let snap = a.snapshot();
    let fewer = vec![Tool::new("read", "Read a note").arg("name", Kind::Text, "Which note").risk(Risk::Read)];
    // Either it refuses, or whatever it resumes with is not the tool that is gone.
    if let Ok(mut b) = Agent::restore(open_cfg(), fewer, &snap) {
        if let Step::Run(c) = b.resume() {
            assert_ne!(c.name, "save", "a tool this host no longer has came back as runnable");
        }
    }
}

// ---- private details -----------------------------------------------------------------------

#[test]
fn a_veil_hides_every_spelling_and_gives_each_back() {
    let v = Veil::new().hide("name", "Somchai Jaidee").hide("phone", "081-234-5678");
    let said = "Call SOMCHAI JAIDEE on 081-234-5678, or somchai jaidee's office. สมชาย ไม่เกี่ยว";
    let hidden = v.cover(said);
    assert!(!hidden.to_lowercase().contains("somchai"), "{hidden}");
    assert!(!hidden.contains("081-234"), "{hidden}");
    assert!(hidden.contains("สมชาย ไม่เกี่ยว"), "text that is not private must stay");
    assert_eq!(v.uncover(&hidden).unwrap().to_lowercase(), said.to_lowercase());
}

#[test]
fn the_longer_private_value_wins_when_one_contains_another() {
    let v = Veil::new().hide("first", "Anna").hide("full", "Anna Lindqvist");
    let hidden = v.cover("Write to Anna Lindqvist, not just Anna");
    assert!(!hidden.contains("Lindqvist") && !hidden.contains("Anna"), "{hidden}");
    assert_eq!(v.uncover(&hidden).unwrap(), "Write to Anna Lindqvist, not just Anna");
}

#[test]
fn empty_blank_and_repeated_values_make_no_placeholders() {
    let v = Veil::new().hide("x", "").hide("y", "   ").hide("name", "Bob").hide("again", "Bob");
    assert_eq!(v.placeholders().len(), 1);
    assert_eq!(v.cover("nothing here"), "nothing here");
    assert!(Veil::new().is_empty());
}

#[test]
fn a_placeholder_the_model_invents_is_refused_not_guessed() {
    let v = Veil::new().hide("name", "Bob");
    assert!(v.uncover("Send to [NAME_7]").is_err());
    assert!(v.uncover("Send to [SECRET_1]").is_err());
    assert_eq!(v.uncover("plain [brackets] and [1]").unwrap(), "plain [brackets] and [1]");
}

#[test]
fn hiding_reaches_inside_nested_json() {
    let v = Veil::new().hide("name", "Bob Ray");
    let args = json!({"to":"Bob Ray","list":["x","Bob Ray's file",{"deep":"BOB RAY"}],"n":3,"ok":true,"none":null});
    let hidden = v.cover_value(&args);
    assert!(!hidden.to_string().to_lowercase().contains("bob ray"), "{hidden}");
    assert_eq!(hidden["n"], 3);
    assert_eq!(hidden["none"], json!(null));
    let back = v.uncover_value(&hidden).unwrap();
    assert_eq!(back["to"], "Bob Ray");
}

#[test]
fn a_private_value_of_regex_or_special_characters_is_matched_literally() {
    let v = Veil::new().hide("code", "a.b*c(d)[e]+?$^|\\");
    let hidden = v.cover("the code a.b*c(d)[e]+?$^|\\ and axb");
    assert!(hidden.contains("axb"), "{hidden}");
    assert!(!hidden.contains("a.b*c"), "{hidden}");
}
