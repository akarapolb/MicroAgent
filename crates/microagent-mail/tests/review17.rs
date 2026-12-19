//! Fixes from the part 17 safety review for mail.

use microagent::Level;
use microagent_files::Folder;
use microagent_mail::{judge_once, Mail};
use serde_json::{json, Value};

const ME: &str = "dana@example.com";

fn mail() -> Mail {
    Mail::new(ME, vec![Folder::new("Documents", "/home/dana/Documents")])
}

fn send(attached: Value) -> Option<microagent::Judged> {
    let args = json!({"to": ["sam@example.com"], "subject": "notes", "text": "here", "attach": ["Documents/notes.txt"]});
    judge_once(&mail(), "Send sam@example.com my notes", "mail_send", args, json!({"attached": attached}))
}

#[test]
fn f1_an_attachment_is_checked_as_it_really_is() {
    // As the driver found it: the same file, its size and fingerprint shown to the person.
    let j = send(json!([{"real": "/home/dana/Documents/notes.txt", "bytes": 120, "sha256": "ab12"}])).expect("asked");
    assert_eq!(j.verdict.level, Level::EveryTime);
    let facts: Vec<String> = j.judgement.facts.iter().map(|f| format!("{}: {}", f.name, f.value)).collect();
    assert!(facts.contains(&"Size: Documents/notes.txt: 120 bytes".to_owned()) && facts.contains(&"Fingerprint: Documents/notes.txt: ab12".to_owned()), "{facts:?}");

    // A link to .env under another name, a file the driver knows to be secret, one that leads
    // outside the folders, and one the driver never reported: none is attached.
    for found in [
        json!([{"real": "/home/dana/Documents/.env"}]),
        json!([{"real": "/home/dana/Documents/notes.txt", "secret": true}]),
        json!([{"real": "/home/dana/.ssh/id_ed25519"}]),
        json!([{"real": "/etc/shadow"}]),
        json!([]),
        Value::Null,
    ] {
        assert!(send(found.clone()).is_none(), "refused: {found}");
    }
}

#[test]
fn f2_the_trash_is_found_by_its_use_and_its_last_name() {
    let mv = |b: &str, special: Option<&str>| {
        let mut f = json!({"exists": true, "from": "sam@example.com", "subject": "hi", "box": "Inbox"});
        if let Some(s) = special {
            f["toSpecial"] = json!(s);
        }
        judge_once(&mail(), "Tidy my mail", "mail_move", json!({"id": "m1", "box": b}), f).unwrap().judgement.effects
    };
    for b in ["INBOX.Trash", "[Google Mail]/Bin", "Papierkorb", "ถังขยะ", "Deleted Items"] {
        assert!(mv(b, None).contains(&microagent::Effect::Delete), "{b}");
    }
    assert!(mv("Old stuff", Some("\\Trash")).contains(&microagent::Effect::Delete));
    assert!(!mv("Receipts", None).contains(&microagent::Effect::Delete));
}
