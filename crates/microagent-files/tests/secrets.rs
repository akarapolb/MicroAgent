//! Step 9.5: files that hold secrets (.env, keys, credentials) ask even to be read.

mod fake;

use fake::{call, folders, script, script_on, FakeDisk};
use microagent::{Answer, Level};
use microagent_files::{judge_once, Files, SECRET_FACT};
use serde_json::json;

fn disk() -> FakeDisk {
    FakeDisk::new()
        .file("/home/dana/Docs/app/.env", "API_KEY=sk-live-123\n")
        .file("/home/dana/Docs/app/.env.example", "API_KEY=\n")
        .file("/home/dana/Docs/app/main.py", "key = os.environ['API_KEY']\n")
        .file("/home/dana/Docs/server.key", "-----BEGIN PRIVATE KEY-----\n")
        .link("/home/dana/Docs/notes.txt", "/home/dana/Docs/app/.env")
}

#[test]
fn reading_a_secret_file_asks_every_time() {
    let mut d = disk();
    let run = script_on(
        fake::agent(),
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/app/.env"})),
            call("files_read", json!({"path": "Docs/app/.env", "again": true})),
            call("files_read", json!({"path": "Docs/server.key"})),
            call("files_read", json!({"path": "Docs/app/.env.example"})),
        ],
        |_| Answer::Task,
    );
    assert_eq!(run.titles(), vec!["Read \"Docs/app/.env\"", "Read \"Docs/app/.env\"", "Read \"Docs/server.key\""], "an example file does not ask");
    for q in &run.asked {
        assert_eq!(q.judged.verdict.level, Level::EveryTime);
        assert_eq!(q.offers, vec![Answer::Once, Answer::No]);
        assert!(q.judged.judgement.facts.iter().any(|f| f.name == "Secrets" && f.value == SECRET_FACT));
        assert!(q.why.contains("may hold passwords, keys or other secrets"), "{}", q.why);
    }
    assert!(run.told("API_KEY=sk-live-123"), "read after the yes");
}

#[test]
fn a_no_keeps_the_secret_from_the_model() {
    let mut d = disk();
    let run = script_on(fake::agent(), &mut d, &[call("files_read", json!({"path": "Docs/app/.env"}))], |_| Answer::No);
    assert_eq!(run.asked.len(), 1);
    assert!(!run.told("sk-live-123"));
    assert!(d.ran.is_empty());
}

#[test]
fn a_link_with_an_innocent_name_is_judged_by_where_it_leads() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_read", json!({"path": "Docs/notes.txt"}))]);
    assert_eq!(run.asked.len(), 1);
    assert_eq!(run.asked[0].judged.verdict.level, Level::EveryTime);
}

#[test]
fn search_leaves_out_secret_files() {
    let mut d = disk();
    let run = script(&mut d, &[call("files_search", json!({"path": "Docs", "text": "api_key"}))]);
    assert!(run.asked.is_empty());
    assert!(run.told("Docs/app/main.py:1: key = os.environ['API_KEY']"));
    assert!(run.told("Docs/app/.env.example:1: API_KEY="));
    assert!(!run.told("sk-live-123"));
    assert!(run.told("(1 line found in files that may hold secrets were left out."));
}

#[test]
fn changing_or_moving_a_secret_file_asks_every_time_too() {
    let mut d = disk();
    let run = script_on(
        fake::agent(),
        &mut d,
        &[
            call("files_read", json!({"path": "Docs/app/.env"})),
            call("files_edit", json!({"path": "Docs/app/.env", "old": "123", "new": "456"})),
            call("files_edit", json!({"path": "Docs/app/.env", "old": "456", "new": "789"})),
            call("files_move", json!({"from": "Docs/server.key", "to": "Site/server.key"})),
            call("files_write", json!({"path": "Docs/.ssh/config", "text": "Host *"})),
        ],
        |_| Answer::Task,
    );
    assert_eq!(run.asked.len(), 5, "{:?}", run.titles());
    assert!(run.asked.iter().all(|q| q.judged.verdict.level == Level::EveryTime));
    assert_eq!(d.text("/home/dana/Docs/app/.env").as_deref(), Some("API_KEY=sk-live-789\n"));
}

#[test]
fn the_driver_may_know_more_than_the_name() {
    let j = judge_once(&Files::new(folders()), "files_read", json!({"path": "Docs/wallet.txt"}), json!({"exists": true, "kind": "file", "real": "/home/dana/Docs/wallet.txt", "secret": true})).unwrap();
    assert_eq!(j.verdict.level, Level::EveryTime);
}
