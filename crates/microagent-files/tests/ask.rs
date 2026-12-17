//! Step 9.3: overwrite and delete ask every time.

mod fake;

use fake::{call, folders, script, script_on, FakeDisk};
use microagent::{Agent, Answer, Config, Effect, Grant, Level, Rules};
use microagent_files::{Files, NAME};
use serde_json::json;

fn disk() -> FakeDisk {
    FakeDisk::new()
        .file("/home/dana/Docs/plan.txt", "Buy ink.\n")
        .file("/home/dana/Docs/list.txt", "pens\n")
        .folder("/home/dana/Docs/old")
        .file("/home/dana/Docs/old/a.txt", "a\n")
        .file("/home/dana/Docs/old/b.txt", "b\n")
}

#[test]
fn a_yes_for_the_task_never_covers_an_overwrite_or_a_delete() {
    let mut d = disk();
    let run = script_on(
        fake::agent(),
        &mut d,
        &[
            call("files_write", json!({"path": "Docs/plan.txt", "text": "one\n"})),
            call("files_write", json!({"path": "Docs/plan.txt", "text": "two\n"})),
            call("files_move", json!({"from": "Docs/list.txt", "to": "Docs/plan.txt"})),
            call("files_delete", json!({"path": "Docs/old"})),
            call("files_delete", json!({"path": "Docs/plan.txt"})),
        ],
        |_| Answer::Task,
    );
    assert_eq!(run.asked.len(), 5, "{:?}", run.titles());
    for q in &run.asked {
        assert_eq!(q.judged.verdict.level, Level::EveryTime, "{}", q.judged.judgement.title);
        assert_eq!(q.offers, vec![Answer::Once, Answer::No], "only once or no");
    }
    assert_eq!(run.asked[0].judged.judgement.effects, vec![Effect::Overwrite]);
    assert_eq!(run.asked[2].judged.judgement.effects, vec![Effect::Change, Effect::Overwrite]);
    let facts = |i: usize| run.asked[i].judged.judgement.facts.iter().map(|f| format!("{}: {}", f.name, f.value)).collect::<Vec<_>>();
    assert!(facts(0).contains(&"New text: one\n".to_owned()), "{:?}", facts(0));
    assert!(facts(2).contains(&"Replaces: what is at Docs/plan.txt now (4 bytes)".to_owned()), "{:?}", facts(2));
    assert!(facts(3).contains(&"Holds: 2 files and folders".to_owned()), "{:?}", facts(3));
    assert!(d.text("/home/dana/Docs/plan.txt").is_none() && d.text("/home/dana/Docs/old/a.txt").is_none());
}

#[test]
fn a_no_leaves_the_files_as_they_were() {
    let mut d = disk();
    let run = script_on(
        fake::agent(),
        &mut d,
        &[call("files_write", json!({"path": "Docs/plan.txt", "text": "gone\n"})), call("files_delete", json!({"path": "Docs/list.txt"}))],
        |_| Answer::No,
    );
    assert_eq!(run.asked.len(), 2);
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some("Buy ink.\n"));
    assert_eq!(d.text("/home/dana/Docs/list.txt").as_deref(), Some("pens\n"));
    assert!(d.ran.is_empty());
}

#[test]
fn a_kept_permission_for_changes_does_not_reach_them() {
    let files = Files::new(folders());
    let always = vec![Grant::new(NAME, "/home/dana/Docs", &[Effect::Change, Effect::Make, Effect::Delete, Effect::Overwrite], true)];
    let mut a = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(files)], Rules::default(), always).unwrap();
    a.set_max_calls(20);
    let mut d = disk();
    let run = script_on(
        a,
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/plan.txt"})),
            call("files_edit", json!({"path": "Docs/plan.txt", "old": "ink", "new": "pens"})),
            call("files_delete", json!({"path": "Docs/list.txt"})),
        ],
        |_| Answer::Once,
    );
    assert_eq!(run.titles(), vec!["Delete \"Docs/list.txt\""], "the edit ran on the kept permission; the delete still asked");
}

#[test]
fn when_nobody_says_whether_a_file_is_there_writing_it_asks_every_time() {
    let j = microagent_files::judge_once(&Files::new(folders()), "files_write", json!({"path": "Docs/new.txt", "text": "x"}), json!({"real": "/home/dana/Docs/new.txt"})).unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Overwrite]);
    assert_eq!(j.verdict.level, Level::EveryTime);
    let j = microagent_files::judge_once(&Files::new(folders()), "files_write", json!({"path": "Docs/new.txt", "text": "x"}), json!({"exists": false, "real": "/home/dana/Docs/new.txt"})).unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Make]);
    assert_eq!(j.verdict.level, Level::Free);
}

#[test]
fn a_picked_folder_itself_is_never_deleted() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_delete", json!({"path": "Docs"})), call("files_delete", json!({"path": "Docs/old/.."}))]);
    assert!(run.asked.is_empty() && d.ran.is_empty());
    assert!(run.told("a picked folder itself cannot be deleted"));
}
