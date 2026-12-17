//! Step 9.2: create, edit and move. An edit fails if the file changed since it was read.

mod fake;

use fake::{agent, call, drive, script, script_on, FakeDisk, Model, PLAN};
use microagent::{Answer, Effect, Level, Step};
use serde_json::json;

fn disk() -> FakeDisk {
    FakeDisk::new().file("/home/dana/Docs/plan.txt", "Buy ink.\nCall Sam.\n").file("/home/dana/Site/index.html", "<h1>Ink</h1>\n")
}

#[test]
fn a_new_file_or_folder_is_made_without_asking() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_folder", json!({"path": "Docs/2026"})), call("files_write", json!({"path": "Docs/2026/list.txt", "text": "pens\n"}))]);
    assert!(run.asked.is_empty(), "{:?}", run.titles());
    assert_eq!(d.text("/home/dana/Docs/2026/list.txt").as_deref(), Some("pens\n"));
    assert!(run.told("Made /") || run.told("Made Docs/2026/list.txt."), "the driver's words reach the model");
    assert!(!run.told("Version:") && !run.told("Undo:"));
}

#[test]
fn an_edit_needs_a_read_first_and_asks_once_for_the_task() {
    let mut d = disk();
    let run = script_on(
        agent(),
        &mut d,
        &[
            call("files_edit", json!({"path": "Docs/plan.txt", "old": "Sam", "new": "Kim"})),
            call("files_read", json!({"path": "Docs/plan.txt"})),
            call("files_edit", json!({"path": "Docs/plan.txt", "old": "Sam", "new": "Kim"})),
            // The new version came back with the edit: no second read is needed.
            call("files_edit", json!({"path": "Docs/plan.txt", "old": "ink", "new": "paper"})),
        ],
        |_| Answer::Task,
    );
    assert!(run.told("Not done: read Docs/plan.txt first"));
    assert_eq!(run.asked.len(), 1, "a yes for the task covers the next edit in the folder");
    let q = &run.asked[0];
    assert_eq!(q.judged.judgement.effects, vec![Effect::Change]);
    assert_eq!(q.judged.verdict.level, Level::Ask);
    let facts: Vec<(&str, &str)> = q.judged.judgement.facts.iter().map(|f| (f.name.as_str(), f.value.as_str())).collect();
    assert!(facts.contains(&("Replace", "Sam")) && facts.contains(&("With", "Kim")), "{facts:?}");
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some("Buy paper.\nCall Kim.\n"));
}

#[test]
fn an_edit_fails_if_the_file_changed_since_it_was_read() {
    let mut d = disk().file("/home/dana/Docs/other.txt", "one\n");
    let mut a = agent();
    let mut model = Model::new(&[
        PLAN.to_owned(),
        call("files_read", json!({"path": "Docs/plan.txt"})),
        call("files_read", json!({"path": "Docs/other.txt"})),
        call("files_edit", json!({"path": "Docs/other.txt", "old": "one", "new": "two"})),
        call("files_edit", json!({"path": "Docs/plan.txt", "old": "Sam", "new": "Kim"})),
    ]);
    let step = a.start("Fix the plan", "");
    let q = match fake::go(&mut a, step, &mut d, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    // While the person looks at the first edit, someone else saves the plan.
    d.put("/home/dana/Docs/plan.txt", "Buy ink.\nCall Sam today.\n");
    let step = a.decide(q.id, Answer::Once).unwrap();
    let run = drive(&mut a, step, &mut d, &mut model, |_| Answer::Once);
    assert!(run.told("Not done: Docs/plan.txt changed since it was read; read it again, then edit"));
    assert!(run.asked.is_empty(), "refused, never asked");
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some("Buy ink.\nCall Sam today.\n"), "the other change is kept");
    assert_eq!(d.text("/home/dana/Docs/other.txt").as_deref(), Some("two\n"));
}

#[test]
fn a_change_between_the_yes_and_the_edit_is_caught_by_the_driver() {
    let mut d = disk();
    let mut a = agent();
    let mut model = Model::new(&[PLAN.to_owned(), call("files_read", json!({"path": "Docs/plan.txt"})), call("files_edit", json!({"path": "Docs/plan.txt", "old": "Sam", "new": "Kim"}))]);
    let step = a.start("Fix the plan", "");
    let q = match fake::go(&mut a, step, &mut d, &mut model) {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    // While the person looks at the question, someone saves the file.
    d.put("/home/dana/Docs/plan.txt", "Buy ink.\nCall Sam now.\n");
    let step = a.decide(q.id, Answer::Once).unwrap();
    let run = drive(&mut a, step, &mut d, &mut model, |_| Answer::Once);
    assert_eq!(run.changed, 1, "the driver looked again and did nothing");
    assert!(run.told("changed since it was read; read it again"), "judged again on the new facts, and refused");
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some("Buy ink.\nCall Sam now.\n"));
}

#[test]
fn an_edit_without_a_version_cannot_be_checked() {
    let mut d = disk();
    d.careless = true;
    let run = script(&mut d, &[call("files_read", json!({"path": "Docs/plan.txt"})), call("files_edit", json!({"path": "Docs/plan.txt", "old": "Sam", "new": "Kim"}))]);
    assert!(run.told("nobody can say whether Docs/plan.txt changed since it was read"));
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some("Buy ink.\nCall Sam.\n"));
}

#[test]
fn a_move_changes_and_keeps_what_was_read() {
    let mut d = disk();
    let run = script(
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/plan.txt"})),
            call("files_move", json!({"from": "Docs/plan.txt", "to": "Docs/old-plan.txt"})),
            call("files_edit", json!({"path": "Docs/old-plan.txt", "old": "Sam", "new": "Kim"})),
            call("files_move", json!({"from": "Docs/old-plan.txt", "to": "Site/plan.txt"})),
        ],
    );
    let t = run.titles();
    assert_eq!(t, vec!["Move \"Docs/plan.txt\" to \"Docs/old-plan.txt\"", "Edit \"Docs/old-plan.txt\"", "Move \"Docs/old-plan.txt\" to \"Site/plan.txt\""]);
    assert_eq!(run.asked[0].judged.judgement.effects, vec![Effect::Change]);
    assert_eq!(run.asked[2].judged.judgement.place, "/home/dana/Docs -> /home/dana/Site", "a move between folders is its own place");
    assert_eq!(d.text("/home/dana/Site/plan.txt").as_deref(), Some("Buy ink.\nCall Kim.\n"));
    assert!(d.text("/home/dana/Docs/plan.txt").is_none());
}

#[test]
fn bad_arguments_never_reach_the_driver() {
    let mut d = disk();
    let run = script(
        &mut d,
        &[
            call("files_move", json!({"from": "Docs", "to": "Site/Docs"})),
            call("files_move", json!({"from": "Docs/a", "to": "Docs/a/b"})),
            call("files_edit", json!({"path": "Docs/plan.txt", "old": "x", "new": "x"})),
        ],
    );
    assert!(d.ran.is_empty() && d.inspected.is_empty());
    for words in ["cannot be moved", "into itself", "nothing would change"] {
        assert!(run.told(words), "{words}");
    }
    let run = script(&mut d, &[call("files_write", json!({"path": "Docs", "text": "x"}))]);
    assert!(run.told("name a file in it"));
    assert!(d.ran.is_empty());
}
