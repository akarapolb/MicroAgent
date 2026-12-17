//! Step 9.6: an unchanged file is not sent twice, and Undo when the driver can.

mod fake;

use fake::{call, folders, script, script_on, FakeDisk};
use microagent::{Answer, Effect, Extension, Level, ToolCall, ToolOutput};
use microagent_files::Files;
use serde_json::json;

const PLAN_TEXT: &str = "Buy ink.\nCall Sam.\n";

fn disk() -> FakeDisk {
    FakeDisk::new().file("/home/dana/Docs/plan.txt", PLAN_TEXT)
}

fn times(run: &fake::Run, words: &str) -> usize {
    run.prompts.last().map_or(0, |p| p.matches(words).count())
}

#[test]
fn a_file_read_twice_is_sent_once() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_read", json!({"path": "Docs/plan.txt"})), call("files_read", json!({"path": "Docs/plan.txt"}))]);
    assert_eq!(times(&run, "Call Sam."), 1, "the text is in the conversation once");
    assert!(run.told("Docs/plan.txt has not changed since you read it in this task"));
    assert_eq!(d.ran.len(), 2, "the driver still looked: only the extension knows it is the same");
}

#[test]
fn a_changed_file_or_again_sends_it_anew() {
    let mut d = disk();
    let mut a = fake::agent();
    let mut model = fake::Model::new(&[
        fake::PLAN.to_owned(),
        call("files_read", json!({"path": "Docs/plan.txt"})),
        call("files_write", json!({"path": "Docs/other.txt", "text": "x"})),
        call("files_edit", json!({"path": "Docs/other.txt", "old": "x", "new": "y"})),
        call("files_read", json!({"path": "Docs/plan.txt"})),
        call("files_read", json!({"path": "Docs/plan.txt", "again": true})),
    ]);
    let step = a.start("Read", "");
    // The edit asks; while it waits, someone changes the plan.
    let q = match fake::go(&mut a, step, &mut d, &mut model) {
        microagent::Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    d.put("/home/dana/Docs/plan.txt", "Buy paper.\n");
    let step = a.decide(q.id, Answer::Once).unwrap();
    let run = fake::drive(&mut a, step, &mut d, &mut model, |_| Answer::Once);
    assert_eq!(times(&run, "Buy paper."), 2, "changed, so sent; then sent again on request");
    assert!(!run.told("has not changed"));
}

#[test]
fn each_part_is_sent_once() {
    let line = format!("{}\n", "word ".repeat(19));
    let mut d = disk().file("/home/dana/Docs/long.txt", &line.repeat(400));
    let run = script(
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/long.txt"})),
            call("files_read", json!({"path": "Docs/long.txt", "part": 2})),
            call("files_read", json!({"path": "Docs/long.txt", "part": 1})),
        ],
    );
    assert!(run.told("Docs/long.txt, part 2 of 3"));
    assert!(run.told("Docs/long.txt (part 1) has not changed since you read it"));
}

#[test]
fn a_change_the_driver_can_undo_says_so_and_undo_puts_it_back() {
    let mut d = disk().can_undo();
    let run = script_on(
        fake::agent(),
        &mut d,
        &[
            call("files_delete", json!({"path": "Docs/plan.txt"})),
            call("files_undo", json!({"id": "u1"})),
        ],
        |_| Answer::Once,
    );
    assert!(run.told("Deleted Docs/plan.txt.\n(This can be undone: files_undo with id \"u1\".)"), "{:?}", run.prompts.last());
    assert!(!run.told("Undo: u1"), "the driver's header is not shown");
    let q = &run.asked[1];
    assert_eq!(q.judged.judgement.title, "Undo: Delete \"Docs/plan.txt\"");
    assert_eq!(q.judged.judgement.effects, vec![Effect::Change]);
    assert_eq!(q.judged.judgement.place, "/home/dana/Docs");
    assert_eq!(q.judged.verdict.level, Level::Ask);
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some(PLAN_TEXT), "back again");
}

#[test]
fn only_changes_of_this_task_can_be_undone_and_only_once() {
    let mut d = disk().can_undo();
    // A change from another task, which the driver could undo.
    d.undo.insert("u99".into(), vec![("/home/dana/Docs/plan.txt".into(), None)]);
    let run = script(
        &mut d,
        &[
            call("files_undo", json!({"id": "u99"})),
            call("files_write", json!({"path": "Docs/new.txt", "text": "x"})),
            call("files_undo", json!({"id": "u1"})),
            call("files_undo", json!({"id": "u1"})),
        ],
    );
    assert!(run.told("Not done: there is no change with that id to undo in this task"));
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some(PLAN_TEXT), "the other task's change stands");
    assert!(d.text("/home/dana/Docs/new.txt").is_none(), "made, then undone");
    let undone = d.ran.iter().filter(|(t, _)| t == "files_undo").count();
    assert_eq!(undone, 1, "the second undo of u1 was refused before the driver");
}

#[test]
fn without_undo_nothing_is_offered() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_write", json!({"path": "Docs/new.txt", "text": "x"}))]);
    assert!(!run.told("can be undone"));
}

#[test]
fn what_was_read_and_what_can_be_undone_are_saved() {
    let mut f = Files::new(folders());
    let read = microagent_files::judge_once(&f, "files_read", json!({"path": "Docs/plan.txt"}), json!({"exists": true, "kind": "file", "real": "/home/dana/Docs/plan.txt", "version": "7"}));
    let mut c = ToolCall::new("files_read", json!({"path": "Docs/plan.txt", "host": "/home/dana/Docs/plan.txt", "part": 1}));
    c.judged = read;
    let _ = f.absorb(&c, ToolOutput::ok("Version: 7\nBuy ink."));
    let mut w = ToolCall::new("files_write", json!({"path": "Docs/new.txt", "host": "/home/dana/Docs/new.txt", "text": "x"}));
    w.judged = microagent_files::judge_once(&f, "files_write", json!({"path": "Docs/new.txt", "text": "x"}), json!({"exists": false, "real": "/home/dana/Docs/new.txt"}));
    let _ = f.absorb(&w, ToolOutput::ok("Undo: u4\nMade it."));
    let saved = f.save();
    let mut g = Files::new(folders());
    g.load("0.1.0", &saved).unwrap();
    assert_eq!(g.save(), saved);
    assert_eq!(saved["undo"][0]["title"], "Make \"Docs/new.txt\"");
    assert_eq!(saved["reads"][0], json!(["Docs/plan.txt", "7"]));
    assert!(g.load("1.0", &saved).is_err());
}
