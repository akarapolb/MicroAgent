//! Step 9.1: list, read and search, with long files coming back in parts.

mod fake;

use fake::{call, script, FakeDisk};
use microagent::{Effect, Extension, Private, ToolCall, ToolOutput};
use microagent_files::{Files, TOOLS};
use serde_json::json;

fn disk() -> FakeDisk {
    FakeDisk::new()
        .file("/home/dana/Docs/plan.txt", "Buy ink.\nCall Sam.\n")
        .folder("/home/dana/Docs/notes")
        .file("/home/dana/Docs/notes/ink.txt", "Black INK is out.\n")
        .file("/home/dana/Site/index.html", "<h1>Ink</h1>\n")
}

#[test]
fn looking_never_asks() {
    let mut d = disk();
    let run = script(
        &mut d,
        &[
            call("files_list", json!({"path": "Docs", "depth": 1})),
            call("files_read", json!({"path": "Docs/plan.txt"})),
            call("files_search", json!({"path": "Docs", "text": "ink"})),
        ],
    );
    assert!(run.asked.is_empty(), "{:?}", run.titles());
    let ran: Vec<&str> = d.ran.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(ran, TOOLS[..3].to_vec());
    assert!(run.told("notes/ink.txt (18 bytes)"));
    assert!(run.told("Docs/plan.txt, 2 lines:\nBuy ink."));
    assert!(!run.told("Version:"), "the driver's header is taken off");
    assert!(run.told("Docs/plan.txt:1: Buy ink.") && run.told("Docs/notes/ink.txt:1: Black INK is out."));
}

#[test]
fn what_a_file_holds_is_private_and_may_carry_orders() {
    let mut files = Files::new(fake::folders());
    let mut c = ToolCall::new("files_read", json!({"path": "Docs/plan.txt", "host": "/home/dana/Docs/plan.txt", "part": 1}));
    c.judged = microagent_files::judge_once(&files, "files_read", json!({"path": "Docs/plan.txt"}), json!({"exists": true, "kind": "file"}));
    let out = files.absorb(&c, ToolOutput::ok("Buy ink."));
    let m = out.marks.expect("marked");
    assert!(m.outside && m.private == Private::Yes);
}

#[test]
fn the_driver_gets_the_full_path_and_the_person_sees_the_short_one() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_read", json!({"path": "/home/dana/Docs/./notes/ink.txt"}))]);
    assert_eq!(d.ran[0].1, "/home/dana/Docs/notes/ink.txt");
    assert!(run.told("Docs/notes/ink.txt, 1 line:"));
}

#[test]
fn a_long_file_comes_in_parts() {
    let line = format!("{}\n", "word ".repeat(19)); // 96 characters
    let long = line.repeat(500);
    let mut d = disk().file("/home/dana/Docs/long.txt", &long);
    let run = script(
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/long.txt"})),
            call("files_read", json!({"path": "Docs/long.txt", "part": 2})),
            call("files_read", json!({"path": "Docs/long.txt", "part": 4})),
            call("files_read", json!({"path": "Docs/long.txt", "part": 9})),
        ],
    );
    assert!(run.told("Docs/long.txt, part 1 of 4, lines 1–166 of 500. Read part 2 next for more.\n"));
    assert!(run.told("Docs/long.txt, part 2 of 4, lines 167–332 of 500."));
    assert!(run.told("Docs/long.txt, part 4 of 4 (the last), lines 499–500 of 500."));
    // No prompt carries the whole file.
    assert!(run.prompts.iter().all(|p| p.matches("word word word word word word word word word word word word word word word word word word word").count() < 500), "never the whole file at once");
    assert!(run.told("has 4 parts; ask for part 1 to 4"));
}

#[test]
fn looks_are_judged_on_the_file_as_it_is() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_read", json!({"path": "Docs/notes"}))]);
    assert!(run.told("that is a folder; list it with files_list"));
    assert!(d.ran.is_empty(), "never run");
    assert_eq!(d.inspected[0].1["kind"], "folder");
    let j = microagent_files::judge_once(&microagent_files::Files::new(fake::folders()), "files_read", json!({"path": "Docs/plan.txt"}), json!({"exists": true, "kind": "file", "size": 18, "real": "/home/dana/Docs/plan.txt"})).unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Look]);
    assert_eq!(j.judgement.place, "/home/dana/Docs");
    assert_eq!(j.judgement.title, "Read \"Docs/plan.txt\"");
}
