//! Step 11.6: no loops, a daily limit, and what to do after a missed run.

mod common;

use common::fake::{folders, FakeDisk};
use common::{alone_seen, call, done, no_tools, Model, BANGKOK, START};
use microagent::{Config, Rules, Step};
use microagent_files::Files;
use microagent_jobs::{Book, Check, Event, Job, Why, DAY, HOUR, MINUTE};
use serde_json::{json, Value};

fn notes(per_day: u32) -> Job {
    Job::from_json(
        &json!({
            "id": "notes", "task": "Write a short summary of each new note next to it",
            "when": {"file": {"folder": "Docs", "match": "*.txt"}},
            "limits": {"per_day": per_day},
            "made": START, "ends": START + 30 * DAY,
        })
        .to_string(),
    )
    .unwrap()
}

fn arrived(name: &str) -> Event {
    Event::file("Docs", &format!("Docs/{name}"), &format!("/home/dana/Docs/{name}"))
}

#[test]
fn a_job_that_writes_to_the_folder_it_watches_does_not_wake_itself() {
    let job = notes(24);
    let mut book = Book::new();
    let mut d = FakeDisk::new().file("/home/dana/Docs/note.txt", "Call Sam about the ink.\n");
    let now = START + HOUR;
    let note = arrived("note.txt");
    assert_eq!(book.begin(&job, now, BANGKOK, Some(&note)), Ok(1));
    let mut a = job.agent(Config::default(), vec![], vec![Box::new(Files::new(folders()))], Rules::default()).unwrap();
    let mut model = Model::new(&[call("files_read", json!({"path": "Docs/note.txt"})), call("files_write", json!({"path": "Docs/note-summary.txt", "text": "Ink: call Sam.\n"})), done("Summarised.")]);
    let step = a.begin(job.input(Some(&note)));
    let end = alone_seen(&mut a, step, &mut d, &mut model, &mut vec![], &mut no_tools, &mut |s| book.note(&job.id, s, now));
    assert!(matches!(end, Step::Done(_)), "{end:?}");
    book.end(&job.id);
    assert!(d.text("/home/dana/Docs/note-summary.txt").is_some());

    // The watcher sees the summary arrive. It matches the job's watch, but the job wrote it.
    let summary = arrived("note-summary.txt");
    assert_eq!(book.check(&job, now + MINUTE, BANGKOK, Some(&summary)), Check::Wait(Why::OwnWrite));
    // Written with other slashes or case by the watcher: still its own.
    let odd = Event::file("Docs", "Docs/Note-Summary.txt", "\\home\\dana\\Docs\\Note-Summary.txt");
    assert_eq!(book.check(&job, now + MINUTE, BANGKOK, Some(&odd)), Check::Wait(Why::OwnWrite));
    // Its read is not a write: a new note from the person still starts it.
    assert_eq!(book.check(&job, now + MINUTE, BANGKOK, Some(&arrived("other.txt"))), Check::Run { late: false });
    // Remembered across a restart, for a week.
    let book = Book::from_json(&book.to_json()).unwrap();
    assert_eq!(book.check(&job, now + 6 * DAY, BANGKOK, Some(&summary)), Check::Wait(Why::OwnWrite));
    assert_eq!(book.check(&job, now + 8 * DAY, BANGKOK, Some(&summary)), Check::Run { late: false });
}

#[test]
fn a_daily_limit_stops_what_gets_past_the_rest() {
    let job = notes(3);
    let mut book = Book::new();
    for i in 0..3 {
        let t = START + u64::from(i) * MINUTE;
        assert_eq!(book.begin(&job, t, BANGKOK, Some(&arrived(&format!("n{i}.txt")))), Ok(i + 1));
        book.end(&job.id);
    }
    assert_eq!(book.check(&job, START + HOUR, BANGKOK, Some(&arrived("n4.txt"))), Check::Wait(Why::DailyLimit));
    // Counted by the local day: in Bangkok the next day starts at 17:00 UTC.
    let midnight = START + 15 * HOUR;
    assert_eq!(book.check(&job, midnight - MINUTE, BANGKOK, Some(&arrived("n4.txt"))), Check::Wait(Why::DailyLimit));
    assert_eq!(book.check(&job, midnight, BANGKOK, Some(&arrived("n4.txt"))), Check::Run { late: false });
}

fn daily(late: &str) -> Job {
    let v: Value = json!({"id": "report", "task": "Write the report", "when": {"daily": [9, 0]}, "limits": {"late": late}, "made": START - HOUR, "ends": START + 30 * DAY});
    Job::from_json(&v.to_string()).unwrap()
}

#[test]
fn a_missed_run_is_skipped_by_default() {
    let job = daily("skip");
    let mut book = Book::new();
    // 09:30 is within the hour: on time.
    assert_eq!(book.check(&job, START + 30 * MINUTE, BANGKOK, None), Check::Run { late: false });
    // The computer was off for three days and wakes at 14:00.
    let back = START + 3 * DAY + 5 * HOUR;
    assert_eq!(book.check(&job, back, BANGKOK, None), Check::Skip);
    assert_eq!(book.begin(&job, back, BANGKOK, None), Err(Check::Skip));
    book.skip(&job.id, back);
    assert_eq!(book.state(&job.id).skipped, 1, "one skip, not one for each missed day");
    assert_eq!(book.check(&job, back + HOUR, BANGKOK, None), Check::Wait(Why::NotDue));
    assert_eq!(book.check(&job, START + 4 * DAY, BANGKOK, None), Check::Run { late: false }, "the next 09:00");
}

#[test]
fn a_missed_run_can_run_once_instead() {
    let job = daily("run_once");
    let mut book = Book::new();
    let back = START + 3 * DAY + 5 * HOUR;
    assert_eq!(book.check(&job, back, BANGKOK, None), Check::Run { late: true });
    assert_eq!(book.begin(&job, back, BANGKOK, None), Ok(1));
    book.end(&job.id);
    assert_eq!(book.check(&job, back + HOUR, BANGKOK, None), Check::Wait(Why::NotDue), "once, not three times");
    assert_eq!(book.state(&job.id).runs, 1);
}
