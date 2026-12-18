//! Step 11.3: the check. Is it due, is it allowed, is it already running? The tests move the clock.

mod common;

use common::{BANGKOK, START};
use microagent_jobs::{Book, Check, Event, Job, Why, DAY, HOUR, MINUTE};
use serde_json::json;

/// START is 09:00 in Bangkok; the job is made an hour later.
fn daily() -> Job {
    Job::from_json(&json!({"id": "report", "task": "Write the daily report", "when": {"daily": [9, 0]}, "made": START + HOUR, "ends": START + 30 * DAY}).to_string()).unwrap()
}

fn on_file() -> Job {
    Job::from_json(&json!({"id": "inbox", "task": "File it", "when": {"file": {"folder": "Inbox", "match": "*.pdf"}}, "made": START, "ends": START + 30 * DAY}).to_string()).unwrap()
}

const RUN: Check = Check::Run { late: false };

#[test]
fn a_daily_job_is_due_once_a_day_at_its_time() {
    let job = daily();
    let mut book = Book::new();
    assert_eq!(book.check(&job, START + 2 * HOUR, BANGKOK, None), Check::Wait(Why::NotDue), "made at 10:00: first runs tomorrow");
    assert_eq!(book.check(&job, START + DAY - MINUTE, BANGKOK, None), Check::Wait(Why::NotDue));
    let morning = START + DAY;
    assert_eq!(book.check(&job, morning, BANGKOK, None), RUN);
    assert_eq!(book.begin(&job, morning, BANGKOK, None), Ok(1));
    book.end(&job.id);
    assert_eq!(book.check(&job, morning + 5 * HOUR, BANGKOK, None), Check::Wait(Why::NotDue), "once a day");
    assert_eq!(book.check(&job, morning + DAY, BANGKOK, None), RUN);
    // An event does not start a scheduled job.
    assert_eq!(book.check(&job, morning + DAY, BANGKOK, Some(&Event::file("Inbox", "Inbox/a.pdf", "/h/Inbox/a.pdf"))), Check::Wait(Why::NotWatched));
}

#[test]
fn a_job_already_running_does_not_start_again_and_one_that_hangs_is_stuck() {
    let job = daily();
    let mut book = Book::new();
    let t = START + DAY;
    assert_eq!(book.begin(&job, t, BANGKOK, None), Ok(1));
    assert_eq!(book.begin(&job, t, BANGKOK, None), Err(Check::Wait(Why::Running)), "claimed in one step");
    assert_eq!(book.check(&job, t + DAY, BANGKOK, None), Check::Wait(Why::Stuck), "an hour is the default");
    assert_eq!(book.check(&job, t + 59 * MINUTE, BANGKOK, None), Check::Wait(Why::Running));
    book.hold(&job.id, t + 10 * MINUTE);
    assert_eq!(book.check(&job, t + DAY, BANGKOK, None), Check::Wait(Why::Held), "waiting for the person is not stuck");
    book.answered(&job.id);
    book.end(&job.id);
    assert_eq!(book.state(&job.id).running, None);
    assert_eq!(book.begin(&job, t + DAY, BANGKOK, None), Ok(2));
}

#[test]
fn an_event_job_starts_only_for_what_it_watches() {
    let job = on_file();
    let mut book = Book::new();
    let pdf = Event::file("Inbox", "Inbox/invoice-7.pdf", "/h/Inbox/invoice-7.pdf");
    assert_eq!(book.check(&job, START + HOUR, BANGKOK, None), Check::Wait(Why::NotDue));
    assert_eq!(book.check(&job, START + HOUR, BANGKOK, Some(&Event::file("Inbox", "Inbox/a.txt", "/h/Inbox/a.txt"))), Check::Wait(Why::NotWatched));
    assert_eq!(book.check(&job, START + HOUR, BANGKOK, Some(&Event::mail("a@b", "a.pdf", ""))), Check::Wait(Why::NotWatched));
    assert_eq!(book.begin(&job, START + HOUR, BANGKOK, Some(&pdf)), Ok(1));
    assert_eq!(book.check(&job, START + HOUR, BANGKOK, Some(&pdf)), Check::Wait(Why::Running));
}

#[test]
fn nothing_runs_after_the_end_date_or_before_it_was_made() {
    let job = on_file();
    let book = Book::new();
    let pdf = Event::file("Inbox", "Inbox/a.pdf", "/h/Inbox/a.pdf");
    assert_eq!(book.check(&job, START - 1, BANGKOK, Some(&pdf)), Check::Wait(Why::NotDue));
    assert_eq!(book.check(&job, START + 30 * DAY, BANGKOK, Some(&pdf)), Check::Wait(Why::Ended));
    assert_eq!(book.check(&daily(), START + 40 * DAY, BANGKOK, None), Check::Wait(Why::Ended));
}

#[test]
fn the_book_is_stored_as_text_between_runs() {
    let job = daily();
    let mut book = Book::new();
    book.begin(&job, START + DAY, BANGKOK, None).unwrap();
    book.hold(&job.id, START + DAY + MINUTE);
    let back = Book::from_json(&book.to_json()).unwrap();
    assert_eq!(back, book);
    assert_eq!(back.check(&job, START + 2 * DAY, BANGKOK, None), Check::Wait(Why::Held));
    assert!(Book::from_json("{}").is_err());
}
