//! Step 9.4: paths are checked twice: by their text, then where links really lead, as the driver
//! reports. Tests for `..`, full paths, and links that lead outside the picked folders.

mod fake;

use fake::{call, folders, script, FakeDisk};
use microagent::{Effect, Level};
use microagent_files::{judge_once, Files};
use serde_json::json;

fn disk() -> FakeDisk {
    FakeDisk::new()
        .file("/home/dana/Docs/plan.txt", "Buy ink.\n")
        .file("/home/dana/Private/diary.txt", "Dear diary\n")
        .file("/etc/passwd", "root:x:0:0\n")
        .file("/home/dana/Site/index.html", "<h1>Ink</h1>\n")
        // A link to a folder outside, one to a file outside, and one to the other picked folder.
        .link("/home/dana/Docs/private", "/home/dana/Private")
        .link("/home/dana/Docs/passwd", "/etc/passwd")
        .link("/home/dana/Docs/site", "/home/dana/Site")
}

#[test]
fn dot_dot_and_full_paths_outside_are_refused_by_their_text() {
    let mut d = disk();
    let run = script(
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/../Private/diary.txt"})),
            call("files_read", json!({"path": "/home/dana/Private/diary.txt"})),
            call("files_read", json!({"path": "/etc/passwd"})),
        ],
    );
    assert!(d.inspected.is_empty() && d.ran.is_empty(), "never reached the driver");
    assert!(run.told("leads outside the folder \"Docs\""));
    assert!(run.told("/etc/passwd is outside the folders the person picked"));
}

#[test]
fn a_link_that_leads_outside_is_refused_after_the_driver_follows_it() {
    let mut d = disk();
    let run = script(
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/private/diary.txt"})),
            call("files_read", json!({"path": "Docs/passwd"})),
            call("files_list", json!({"path": "Docs/private"})),
            call("files_write", json!({"path": "Docs/private/new.txt", "text": "x"})),
            call("files_move", json!({"from": "Docs/plan.txt", "to": "Docs/private/plan.txt"})),
            call("files_delete", json!({"path": "Docs/passwd/.."})),
        ],
    );
    assert!(d.ran.is_empty(), "nothing ran: {:?}", d.ran);
    assert!(run.asked.is_empty(), "refused, never asked: {:?}", run.titles());
    assert!(run.told("Docs/private/diary.txt leads outside the folders the person picked (to /home/dana/Private/diary.txt), through a link"));
    assert!(run.told("Docs/passwd leads outside the folders the person picked (to /etc/passwd)"));
    assert!(run.told("Docs/private/new.txt leads outside"), "a new file is checked by its folder");
    assert!(run.told("Docs/private/plan.txt leads outside"), "a move is checked at both ends");
    assert!(run.told("a picked folder itself cannot be deleted"), "Docs/passwd/.. is Docs, by its text");
    assert_eq!(d.text("/home/dana/Private/diary.txt").as_deref(), Some("Dear diary\n"));
}

#[test]
fn a_link_inside_the_folders_works_and_is_shown() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_read", json!({"path": "Docs/site/index.html"})), call("files_edit", json!({"path": "Docs/site/index.html", "old": "Ink", "new": "Pens"}))]);
    assert!(run.told("<h1>Ink</h1>"));
    let q = &run.asked[0];
    assert_eq!(q.judged.judgement.place, "/home/dana/Site", "the place is where the file really is");
    assert!(q.judged.judgement.facts.iter().any(|f| f.name == "It leads to" && f.value == "Site/index.html"));
    assert_eq!(d.text("/home/dana/Site/index.html").as_deref(), Some("<h1>Pens</h1>\n"));
}

#[test]
fn a_link_changed_after_the_yes_is_caught_by_the_second_look() {
    // The person allows an edit; then the folder becomes a link to somewhere else.
    let mut d = disk().folder("/home/dana/Docs/notes").file("/home/dana/Docs/notes/a.txt", "a\n").file("/home/dana/Private/a.txt", "a\n");
    let mut a = fake::agent();
    let mut model = fake::Model::new(&[fake::PLAN.to_owned(), call("files_read", json!({"path": "Docs/notes/a.txt"})), call("files_edit", json!({"path": "Docs/notes/a.txt", "old": "a", "new": "b"}))]);
    let step = a.start("Edit", "");
    let q = match fake::go(&mut a, step, &mut d, &mut model) {
        microagent::Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    d.entries.retain(|k, _| !k.starts_with("/home/dana/Docs/notes"));
    d.entries.insert("/home/dana/Docs/notes".into(), fake::Entry::Link("/home/dana/Private".into()));
    let step = a.decide(q.id, microagent::Answer::Once).unwrap();
    let run = fake::drive(&mut a, step, &mut d, &mut model, |_| microagent::Answer::Once);
    assert_eq!(run.changed, 1);
    assert!(run.told("Docs/notes/a.txt leads outside"));
    assert_eq!(d.text("/home/dana/Private/a.txt").as_deref(), Some("a\n"), "untouched");
}

#[test]
fn a_driver_that_does_not_say_where_a_path_leads_makes_it_unclear() {
    let files = Files::new(folders());
    let j = judge_once(&files, "files_read", json!({"path": "Docs/plan.txt"}), json!({"exists": true, "kind": "file"})).unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Look, Effect::Unclear]);
    assert_eq!(j.verdict.level, Level::Ask);
    // A refused call never gets as far as a judgement to show.
    assert!(judge_once(&files, "files_read", json!({"path": "Docs/plan.txt"}), json!({"exists": true, "kind": "file", "link": true})).is_none(), "a link nobody followed");
    let mut d = disk();
    d.careless = true;
    let run = script(&mut d, &[call("files_read", json!({"path": "Docs/site/index.html"}))]);
    assert!(run.told("Docs/site/index.html is a link, and the app did not say where it leads"));
    assert!(d.ran.is_empty());
    // On Windows, the path the driver gets back from following links starts with \\?\.
    let win = Files::new(vec![microagent_files::Folder::new("Docs", "C:\\Users\\dana\\Documents")]);
    let j = judge_once(&win, "files_read", json!({"path": "docs\\plan.txt"}), json!({"exists": true, "kind": "file", "real": "\\\\?\\C:\\Users\\Dana\\Documents\\plan.txt"})).unwrap();
    assert_eq!(j.verdict.level, Level::Free);
    assert!(judge_once(&win, "files_read", json!({"path": "Docs\\plan.txt"}), json!({"exists": true, "kind": "file", "real": "\\\\?\\C:\\Users\\dana\\Desktop\\plan.txt"})).is_none());
}
