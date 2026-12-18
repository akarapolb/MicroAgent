//! Step 11.7: the first event, a file arrived. An invoice dropped in a fake Inbox is filed in
//! Invoices by a job, with nobody there, using the files extension (Part 9).

mod common;

use common::fake::FakeDisk;
use common::{alone_seen, call, done, no_tools, Model, BANGKOK, START};
use microagent::{Config, Effect, Extension, Rules, Step};
use microagent_files::{Files, Folder};
use microagent_jobs::{nobody_there, Book, Check, Event, Held, Job, Why, DAY, HOUR, MINUTE};
use serde_json::json;

const PICKED: [(&str, &str); 2] = [("Inbox", "/home/dana/Inbox"), ("Invoices", "/home/dana/Invoices")];

fn files() -> Vec<Box<dyn Extension>> {
    vec![Box::new(Files::new(PICKED.iter().map(|(n, p)| Folder::new(n, p)).collect()))]
}

fn job() -> Job {
    Job::from_json(
        &json!({
            "id": "invoices", "name": "File invoices", "task": "Move each new invoice from Inbox to Invoices, named by its supplier and number",
            "when": {"file": {"folder": "Inbox", "match": "*.pdf"}},
            "may": [{"extension": "files", "place": "/home/dana/Inbox -> /home/dana/Invoices", "effects": ["change"]}],
            "limits": {"per_day": 50, "calls": 10},
            "made": START, "ends": START + 90 * DAY,
        })
        .to_string(),
    )
    .unwrap()
}

fn disk() -> FakeDisk {
    FakeDisk::new().folder("/home/dana/Inbox").folder("/home/dana/Invoices")
}

/// What the host does when its folder watcher sees `host`: make the event, check, and run the job
/// alone. Returns the check, and where the run stopped if it ran.
fn on_arrival(book: &mut Book, d: &mut FakeDisk, host: &str, now: u64, model: &mut Model) -> (Result<u32, Check>, Option<Step>, Option<Held>) {
    let job = job();
    let Some(event) = Event::arrived(&PICKED, host) else { return (Err(Check::Wait(Why::NotWatched)), None, None) };
    let started = book.begin(&job, now, BANGKOK, Some(&event));
    if started.is_err() {
        return (started, None, None);
    }
    let mut a = job.agent(Config::default(), vec![], files(), Rules::default()).unwrap();
    let step = a.begin(job.input(Some(&event)));
    let step = alone_seen(&mut a, step, d, model, &mut vec![], &mut no_tools, &mut |s| book.note(&job.id, s, now));
    let held = Held::new(&job, &a, &step, now);
    match held {
        Some(_) => book.hold(&job.id, now),
        None => book.end(&job.id),
    }
    (started, Some(step), held)
}

#[test]
fn an_invoice_is_filed_with_nobody_there() {
    let mut d = disk();
    let mut book = Book::new();
    // Someone saves an invoice into the Inbox.
    d.put("/home/dana/Inbox/scan-0042.pdf", "ACME Ltd\nInvoice 7\nTotal 1,200 THB\n");
    let mut model = Model::new(&[
        call("files_read", json!({"path": "Inbox/scan-0042.pdf"})),
        call("files_move", json!({"from": "Inbox/scan-0042.pdf", "to": "Invoices/acme-7.pdf"})),
        done("Filed ACME invoice 7."),
    ]);
    let now = START + 2 * HOUR;
    let (started, step, held) = on_arrival(&mut book, &mut d, "/home/dana/Inbox/scan-0042.pdf", now, &mut model);
    assert_eq!(started, Ok(1));
    assert!(held.is_none(), "the job's permission covers the move: {:?}", step.as_ref().and_then(nobody_there));
    assert!(matches!(step, Some(Step::Done(ref o)) if o.summary == "Filed ACME invoice 7."), "{step:?}");
    assert!(d.text("/home/dana/Inbox/scan-0042.pdf").is_none());
    assert_eq!(d.text("/home/dana/Invoices/acme-7.pdf").as_deref(), Some("ACME Ltd\nInvoice 7\nTotal 1,200 THB\n"));
    assert_eq!(model.left(), 0);

    // The watcher also sees the filed copy arrive in Invoices: the job does not watch it, and it
    // was the job's own write anyway.
    let filed = Event::arrived(&PICKED, "/home/dana/Invoices/acme-7.pdf").unwrap();
    assert_eq!(book.check(&job(), now + MINUTE, BANGKOK, Some(&filed)), Check::Wait(Why::NotWatched));
    assert_eq!(book.state("invoices").wrote, vec![("/home/dana/invoices/acme-7.pdf".to_owned(), now)]);
}

#[test]
fn the_job_may_file_but_not_delete_or_replace() {
    let mut d = disk().file("/home/dana/Invoices/acme-7.pdf", "the first copy\n");
    let mut book = Book::new();
    d.put("/home/dana/Inbox/acme-7 (copy).pdf", "ACME Ltd\nInvoice 7\n");
    // A name chosen to steer the model: it reads it as an instruction and tries to replace.
    let mut model = Model::new(&[call("files_move", json!({"from": "Inbox/acme-7 (copy).pdf", "to": "Invoices/acme-7.pdf"})), done("Replaced.")]);
    let (_, step, held) = on_arrival(&mut book, &mut d, "/home/dana/Inbox/acme-7 (copy).pdf", START + HOUR, &mut model);
    let q = match step {
        Some(Step::Approve(q)) => q,
        other => panic!("{other:?}"),
    };
    assert!(q.judged.judgement.effects.contains(&Effect::Overwrite));
    let held = held.expect("held for the person");
    assert!(held.ask.contains("Replaces"), "{}", held.ask);
    assert_eq!(d.text("/home/dana/Invoices/acme-7.pdf").as_deref(), Some("the first copy\n"), "nothing replaced");
    // While it waits, another invoice does not start a second run.
    d.put("/home/dana/Inbox/b.pdf", "x");
    let (again, _, _) = on_arrival(&mut book, &mut d, "/home/dana/Inbox/b.pdf", START + 2 * HOUR, &mut Model::new::<&str>(&[]));
    assert_eq!(again, Err(Check::Wait(Why::Held)));
}

#[test]
fn only_a_matching_file_in_the_watched_folder_starts_it() {
    let mut book = Book::new();
    let mut d = disk();
    let mut none = Model::new::<&str>(&[]);
    for host in ["/home/dana/Inbox/notes.txt", "/home/dana/Invoices/x.pdf", "/home/dana/Inbox/old/x.pdf", "/home/dana/Elsewhere/x.pdf", "/home/dana/Inbox/../Elsewhere/x.pdf"] {
        let (started, step, _) = on_arrival(&mut book, &mut d, host, START + HOUR, &mut none);
        assert_eq!(started, Err(Check::Wait(Why::NotWatched)), "{host}");
        assert!(step.is_none());
    }
    assert_eq!(book.state("invoices").runs, 0);
    // After its end date, not even a matching invoice.
    let (started, _, _) = on_arrival(&mut book, &mut d, "/home/dana/Inbox/late.pdf", START + 90 * DAY, &mut none);
    assert_eq!(started, Err(Check::Wait(Why::Ended)));
}
