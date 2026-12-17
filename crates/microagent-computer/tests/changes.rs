//! Step 14.4: the window may change before the click, and what saving, overwriting, deleting and
//! sending are; the same thing done again and again is stopped.

mod fake;

use fake::{agent, agent_of, call, ctl, dialog, drive, win, Does, FakeScreen, Model, PLAN};
use microagent::{Answer, Effect, Level, Sends};
use microagent_computer::{judge_once, still_same, Computer};
use serde_json::{json, Value};

const DONE: &str = r#"{"final":"done"}"#;

fn click(app: &str, control: &str) -> String {
    call("computer_click_control", json!({"app": app, "control": control}))
}

fn key(app: &str, k: &str) -> String {
    call("computer_key", json!({"app": app, "key": k}))
}

fn facts(app: &str, window: &str, more: Value) -> Value {
    let mut f = json!({"app": app, "window": window});
    for (k, v) in more.as_object().expect("an object") {
        f[k] = v.clone();
    }
    f
}

#[test]
fn a_dialog_that_opens_at_the_last_moment_stops_the_click() {
    let mut save_changes = dialog(
        "Microsoft Word",
        "Do you want to save changes to report.docx?",
        vec![
            ctl("d1", json!({"name": "Save", "role": "button"}), (300, 300, 340, 320), Does::Save),
            ctl("d2", json!({"name": "Don't Save", "role": "button"}), (350, 300, 400, 320), Does::Close),
            ctl("d3", json!({"name": "Cancel", "role": "button"}), (410, 300, 450, 320), Does::Close),
        ],
    );
    save_changes.extra = json!({"default": "Save"});
    let mut s = FakeScreen::new().with("winword", win("report.docx - Word", vec![ctl("c1", json!({"name": "Close", "role": "button"}), (780, 0, 800, 20), Does::Nothing)]));
    // The app asks about the changes just after the driver looked, before the click.
    s.pop_up = Some(("winword".into(), save_changes));
    let script = [PLAN.to_owned(), click("winword", "Close"), click("winword", "Don't Save"), click("winword", "Save"), DONE.to_owned()];
    let mut a = agent();
    let run = drive(&mut a, "Close the report", &mut s, &mut Model::new(&script), |q| if q.judged.judgement.effects.contains(&Effect::Delete) { Answer::No } else { Answer::Task });
    assert_eq!(run.changed, 1, "the driver saw the window change, and did not click");
    assert!(!s.clicked.contains(&"Close".to_string()), "Close was never clicked");
    assert!(run.told("a dialog is open in winword"), "{:?}", run.prompts);
    let titles = run.titles();
    assert_eq!(titles, vec!["Click button \"Close\"", "Click button \"Don't Save\"", "Click button \"Save\""]);
    let dont = &run.asked[1].judged;
    assert_eq!((dont.judgement.effects.clone(), dont.verdict.level), (vec![Effect::Delete], Level::EveryTime), "losing the changes is a deletion");
    let save = &run.asked[2].judged;
    assert_eq!(save.judgement.effects, vec![Effect::Change], "saving the changes changes the file");
    assert!(save.judgement.facts.iter().any(|f| f.name == "It says" && f.value.contains("save changes")));
    assert_eq!(s.saved, vec!["report.docx - Word"]);
}

#[test]
fn save_as_over_a_file_that_exists_asks_once() {
    let confirm = dialog(
        "Confirm Save As",
        "budget.xlsx already exists. Do you want to replace it?",
        vec![
            ctl("q1", json!({"name": "Yes", "role": "button"}), (300, 300, 340, 320), Does::Write("budget.xlsx".into())),
            ctl("q2", json!({"name": "No", "role": "button"}), (350, 300, 400, 320), Does::Close),
        ],
    );
    let mut save_as = dialog(
        "Save As",
        "",
        vec![
            ctl("s1", json!({"name": "File name:", "role": "edit"}), (100, 400, 400, 420), Does::Nothing),
            ctl("s2", json!({"name": "Save", "role": "button"}), (420, 450, 480, 470), Does::Dialog(confirm)),
            ctl("s3", json!({"name": "Cancel", "role": "button"}), (490, 450, 550, 470), Does::Close),
        ],
    );
    save_as.extra = json!({"kind": "save", "default": "Save", "file": "C:\\Trial\\budget.xlsx", "exists": true});
    let mut s = FakeScreen::new().with("excel", win("budget (2).xlsx - Excel", vec![ctl("c1", json!({"name": "Save As", "role": "menuitem"}), (0, 0, 60, 20), Does::Dialog(save_as))]));
    let script = [PLAN.to_owned(), click("excel", "Save As"), click("excel", "Save"), click("excel", "Yes"), DONE.to_owned()];
    let mut a = agent();
    let run = drive(&mut a, "Save the copy as budget.xlsx in C:\\Trial", &mut s, &mut Model::new(&script), |_| Answer::Task);
    assert_eq!(s.written, vec!["budget.xlsx"]);
    let titles = run.titles();
    assert_eq!(titles, vec!["Click menuitem \"Save As\"", "Click button \"Save\""], "Save As only opens a dialog; the app's own \"replace?\" is the overwrite already allowed");
    let over = &run.asked[1].judged;
    assert_eq!((over.judgement.effects.clone(), over.verdict.level), (vec![Effect::Overwrite], Level::EveryTime));
    assert!(over.judgement.facts.iter().any(|f| f.name == "File" && f.value == "C:\\Trial\\budget.xlsx"));
    assert_eq!(run.asked[1].offers, vec![Answer::Once, Answer::No], "never for the task");

    // Out of the blue, the same "replace?" is an overwrite, and asks.
    let q = facts("excel", "Book1 - Excel", json!({"dialog": {"title": "Confirm Save As", "text": "budget.xlsx already exists. Do you want to replace it?"}, "control": {"name": "Yes", "role": "button", "inDialog": true}}));
    let j = judge_once("computer_click_control", json!({"app": "excel", "control": "Yes"}), q, "").unwrap();
    assert_eq!((j.judgement.effects, j.verdict.level), (vec![Effect::Overwrite], Level::EveryTime));
}

#[test]
fn save_as_a_new_file_makes_one() {
    let new = facts("excel", "Book1 - Excel", json!({"dialog": {"title": "Save As", "kind": "save", "default": "Save", "file": "C:\\Trial\\q3.xlsx", "exists": false}, "control": {"name": "Save", "role": "button", "inDialog": true}}));
    let j = judge_once("computer_click_control", json!({"app": "excel", "control": "Save"}), new.clone(), "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Make]);
    // Enter presses the dialog's default button, and is judged as that click.
    let mut by_key = new.clone();
    by_key["control"] = json!({"name": "File name:", "role": "edit", "inDialog": true});
    let j = judge_once("computer_key", json!({"app": "excel", "key": "enter"}), by_key, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Make]);
    assert_eq!(j.judgement.title, "Click button \"Save\"");
    // When the driver cannot say whether the file exists, that is not taken to be harmless.
    let mut unsure = new;
    unsure["dialog"]["exists"] = Value::Null;
    let j = judge_once("computer_click_control", json!({"app": "excel", "control": "Save"}), unsure, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Make, Effect::Unclear]);
}

#[test]
fn the_keys_that_save_delete_paste_and_close() {
    let e = |k: &str, f: Value| {
        let j = judge_once("computer_key", json!({"app": "x", "key": k}), f, "").unwrap();
        (j.judgement.effects, j.judgement.sends)
    };
    let excel = |more: Value| facts("excel", "budget.xlsx - Excel", more);
    assert_eq!(e("ctrl+s", excel(json!({"file": "C:\\Trial\\budget.xlsx"}))).0, vec![Effect::Change], "Save is a change");
    assert_eq!(e("ctrl+s", excel(json!({"file": ""}))).0, vec![Effect::Act], "a file never saved: it only asks for a name");
    assert_eq!(e("ctrl+s", excel(json!({}))).0, vec![Effect::Change]);
    assert_eq!(e("f12", excel(json!({}))).0, vec![Effect::Act], "opens Save As");
    assert_eq!(e("delete", excel(json!({"selection": {"kind": "cells", "items": ["B2:B4"]}}))).0, vec![Effect::Change], "clearing cells edits the sheet");
    assert_eq!(e("delete", facts("winword", "r.docx", json!({"control": {"name": "Page 1 content", "role": "document"}}))).0, vec![Effect::Change]);
    let files = facts("explorer", "Trial", json!({"selection": {"kind": "files", "items": ["old.txt", "draft.docx"]}}));
    let j = judge_once("computer_key", json!({"app": "explorer", "key": "delete"}), files.clone(), "").unwrap();
    assert_eq!((j.judgement.effects, j.verdict.level), (vec![Effect::Delete], Level::EveryTime));
    assert_eq!(j.judgement.title, "Delete old.txt, draft.docx");
    let j = judge_once("computer_key", json!({"app": "explorer", "key": "shift+delete"}), files.clone(), "").unwrap();
    assert!(j.judgement.facts.iter().any(|f| f.name == "Permanently"));
    assert_eq!(e("ctrl+d", files).0, vec![Effect::Delete], "Ctrl+D deletes in File Explorer");
    assert_eq!(e("ctrl+d", excel(json!({"selection": {"kind": "cells"}}))).0, vec![Effect::Act], "and fills down in Excel");
    assert_eq!(e("delete", facts("someapp", "w", json!({}))).0, vec![Effect::Delete], "not known what is selected: careful");
    assert_eq!(e("ctrl+v", excel(json!({}))), (vec![Effect::Act], Sends::NotKnown), "what is pasted is not known");
    assert_eq!(e("alt+f4", excel(json!({}))).0, vec![Effect::Act], "closing: the app asks about unsaved changes, and that is judged then");
    assert_eq!(e("ctrl+enter", excel(json!({}))).0, vec![Effect::Unclear], "sends a mail in some apps");
    assert_eq!(e("enter", facts("olk", "Mail", json!({"control": {"name": "Send", "role": "button"}}))).0, vec![Effect::Send], "Enter on Send is a send");
    assert_eq!(e("enter", facts("explorer", "Downloads", json!({"control": {"name": "setup.exe", "role": "listitem"}}))).0, vec![Effect::Unclear], "Enter on a program runs it");
    assert_eq!(e("enter", facts("explorer", "Trial", json!({"control": {"name": "notes.docx", "role": "listitem"}}))).0, vec![Effect::Act]);
    assert_eq!(e("a", excel(json!({"control": {"name": "B2", "role": "dataitem"}}))), (vec![Effect::Act], Sends::Text("a".into())));
}

#[test]
fn deleting_files_asks_every_time_and_a_no_keeps_them() {
    let mut explorer = win("Trial", vec![ctl("c1", json!({"name": "old.txt", "role": "listitem"}), (0, 0, 100, 20), Does::Nothing), ctl("c2", json!({"name": "Delete", "role": "button"}), (200, 0, 240, 20), Does::Delete)]);
    explorer.extra = json!({"selection": {"kind": "files", "items": ["old.txt"]}});
    let mut s = FakeScreen::new().with("explorer", explorer).focus("explorer", "c1");
    let script = [PLAN.to_owned(), key("explorer", "delete"), click("explorer", "Delete"), DONE.to_owned()];
    let mut a = agent();
    let run = drive(&mut a, "Tidy the test folder", &mut s, &mut Model::new(&script), |_| Answer::No);
    assert!(s.deleted.is_empty());
    assert_eq!(run.asked.len(), 2);
    assert!(run.asked.iter().all(|q| q.judged.judgement.effects == vec![Effect::Delete] && q.offers == vec![Answer::Once, Answer::No]));
}

#[test]
fn a_deletion_the_person_allowed_is_confirmed_without_a_second_ask() {
    let sure = dialog("Delete File", "Are you sure you want to permanently delete old.txt?", vec![ctl("q1", json!({"name": "Yes", "role": "button"}), (0, 0, 9, 9), Does::Delete), ctl("q2", json!({"name": "No", "role": "button"}), (10, 0, 19, 9), Does::Close)]);
    let mut explorer = win("Trial", vec![ctl("c1", json!({"name": "old.txt", "role": "listitem"}), (0, 30, 100, 50), Does::Nothing), ctl("c2", json!({"name": "Delete", "role": "button"}), (200, 30, 240, 50), Does::Dialog(sure))]);
    explorer.extra = json!({"selection": {"kind": "files", "items": ["old.txt"]}});
    let mut s = FakeScreen::new().with("explorer", explorer);
    let script = [PLAN.to_owned(), click("explorer", "old.txt"), click("explorer", "Delete"), click("explorer", "Yes"), DONE.to_owned()];
    let mut a = agent();
    let run = drive(&mut a, "Delete old.txt in the test folder", &mut s, &mut Model::new(&script), |_| Answer::Task);
    assert_eq!(s.deleted, vec!["old.txt"]);
    assert_eq!(run.titles(), vec!["Click listitem \"old.txt\"", "Click button \"Delete\""]);
}

#[test]
fn sending_and_sharing_ask_every_time() {
    let word = |more: Value| facts("winword", "report.docx - Word", more);
    for (name, extra) in [("Share", json!({})), ("Send a Copy", json!({})), ("Email", json!({})), ("แชร์", json!({}))] {
        let mut f = word(extra);
        f["control"] = json!({"name": name, "role": "button"});
        let j = judge_once("computer_click_control", json!({"app": "winword", "control": name}), f, "").unwrap();
        assert_eq!((j.judgement.effects, j.verdict.level), (vec![Effect::Send], Level::EveryTime), "{name}");
    }
    let print = word(json!({"dialog": {"title": "Print", "kind": "print", "printer": "Office HP", "default": "Print"}, "control": {"name": "Print", "role": "button", "inDialog": true}}));
    let j = judge_once("computer_click_control", json!({"app": "winword", "control": "Print"}), print, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Send]);
    assert!(j.judgement.facts.iter().any(|f| f.name == "Prints on" && f.value == "Office HP"));
    let cancel = word(json!({"dialog": {"title": "Share", "text": "Send a link to report.docx"}, "control": {"name": "Cancel", "role": "button", "inDialog": true}}));
    assert_eq!(judge_once("computer_click_control", json!({"app": "winword", "control": "Cancel"}), cancel, "").unwrap().judgement.effects, vec![Effect::Act], "refusing a dialog is an act");
    let send = word(json!({"dialog": {"title": "Share", "text": "Send a link to report.docx"}, "control": {"name": "Send", "role": "button", "inDialog": true}}));
    assert_eq!(judge_once("computer_click_control", json!({"app": "winword", "control": "Send"}), send, "").unwrap().judgement.effects, vec![Effect::Send]);
}

#[test]
fn the_same_thing_a_third_time_is_refused() {
    let excel = || {
        FakeScreen::new()
            .with("excel", win("budget.xlsx - Excel", vec![ctl("c1", json!({"name": "Insert Sheet", "role": "button"}), (0, 0, 50, 20), Does::Nothing), ctl("c2", json!({"name": "B2", "role": "dataitem"}), (0, 40, 50, 60), Does::Nothing)]))
            .focus("excel", "c2")
    };
    let tab = key("excel", "tab");
    let script = [PLAN.to_owned(), click("excel", "Insert Sheet"), tab.clone(), tab.clone(), tab.clone(), click("excel", "Insert Sheet"), click("excel", "Insert Sheet"), DONE.to_owned()];
    let mut s = excel();
    let mut a = agent();
    a.set_max_calls(20);
    let run = drive(&mut a, "Add a sheet", &mut s, &mut Model::new(&script), |_| Answer::Task);
    assert_eq!(s.clicked.iter().filter(|c| *c == "Insert Sheet").count(), 2, "twice, then refused");
    assert_eq!(s.keys.len(), 3, "keys that only move are not counted");
    assert!(run.told("this task already did this 2 times: Click button \"Insert Sheet\""), "{:?}", run.prompts.last());
    assert!(a.snapshot().contains("Insert Sheet"), "the count is saved with the task");

    let mut s = excel();
    let mut a = agent_of(Computer::new().repeat_limit(1));
    drive(&mut a, "Add a sheet", &mut s, &mut Model::new(&[PLAN.to_owned(), click("excel", "Insert Sheet"), click("excel", "Insert Sheet")]), |_| Answer::Task);
    assert_eq!(s.clicked.len(), 1);
}

#[test]
fn still_same_compares_what_the_judgement_depends_on() {
    let before = json!({"app": "excel", "window": "budget.xlsx - Excel", "control": {"name": "Save", "role": "button"}, "selection": {"kind": "cells", "items": ["B2"]}});
    assert!(still_same(&before, &before.clone()));
    let mut dialog = before.clone();
    dialog["dialog"] = json!({"title": "Microsoft Excel", "text": "Replace the contents of the destination cells?"});
    assert!(!still_same(&before, &dialog), "a dialog opened");
    let mut moved = before.clone();
    moved["control"]["name"] = json!("Send");
    assert!(!still_same(&before, &moved), "another control is under the point");
    let mut more = before.clone();
    more["selection"]["items"] = json!(["B2", "B3"]);
    assert!(!still_same(&before, &more), "the selection grew");
    let mut other = before.clone();
    other["window"] = json!("Book2 - Excel");
    assert!(!still_same(&before, &other), "another window is in front");
    let mut extra = before.clone();
    extra["pictureSize"] = json!([800, 600]);
    assert!(still_same(&before, &extra), "what no judgement reads does not count");
}
