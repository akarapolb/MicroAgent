//! Step 11.1: a task waits for a time or an event, always with an end date, saved while it waits.

mod common;

use common::{call, done, until_other, Model, BANGKOK, START};
use microagent::{Agent, Config, Extension, Reopen, Rules, Step, ToolOutput};
use microagent_jobs::{Event, Wait, Waiting, Waits, Watch, Woke, DAY, HOUR, WAIT};
use serde_json::json;

fn agent() -> Agent {
    Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(Waits)], Rules::default(), vec![]).unwrap()
}

fn exts() -> Vec<Box<dyn Extension>> {
    vec![Box::new(Waits)]
}

/// Starts a task whose model asks to wait with `args`, and puts it away at the `wait` call.
fn put_away(args: serde_json::Value, then: &[String]) -> (Waiting, Model) {
    let mut script = vec![r#"{"plan":["wait","report"]}"#.to_owned(), call(WAIT, args)];
    script.extend(then.iter().cloned());
    let mut model = Model::new(&script);
    let mut a = agent();
    let step = a.start("Check on the order next week", "");
    let c = match until_other(&mut a, step, &mut model, &mut vec![]) {
        Step::Run(c) => c,
        other => panic!("{other:?}"),
    };
    assert_eq!(c.name, WAIT);
    let wait = Wait::from_call(&c, START).unwrap();
    // The host saves after receiving Run, before carrying it out (contract, section 5).
    (Waiting::new(wait, &c, a.snapshot(), a.revision()), model)
}

/// Opens a waiting task and gives the wait call its result.
fn wake(w: &Waiting, out: ToolOutput) -> Agent {
    let mut a = Agent::open(Config::default(), vec![], &w.snapshot, Reopen::new(exts()).sealed(true).latest(w.revision)).unwrap();
    let c = match a.resume() {
        Step::Check(c) => c,
        other => panic!("a call handed over before saving comes back as Check: {other:?}"),
    };
    assert_eq!(c.call, w.call);
    let step = a.result(c.id, out);
    assert!(matches!(step, Step::Ask(_)), "{step:?}");
    a
}

#[test]
fn a_task_saved_for_a_week_then_woken() {
    let (w, mut model) = put_away(json!({"hours": 168}), &[done("The order arrived.")]);
    // Stored as text, as a host would, and read back.
    let w = Waiting::from_json(&w.to_json()).unwrap();
    assert_eq!(w.wait.ends, START + 7 * DAY);
    assert!(w.wake(START + 6 * DAY, None, BANGKOK).is_none(), "not yet");
    assert!(w.wake(START + 7 * DAY - 1, Some(&Event::file("Inbox", "Inbox/a.pdf", "/h/Inbox/a.pdf")), BANGKOK).is_none(), "a time wait ignores events");
    let out = w.wake(START + 7 * DAY + 5 * HOUR, None, BANGKOK).expect("a week has passed");
    assert!(out.text.contains("it is now 2026-12-24 14:00"), "{}", out.text);
    let mut a = wake(&w, out);
    let mut prompts = vec![];
    let step = a.resume();
    let end = until_other(&mut a, step, &mut model, &mut prompts);
    assert!(prompts[0].contains("The wait is over"), "{}", prompts[0]);
    match end {
        Step::Done(o) => assert_eq!(o.summary, "The order arrived."),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_wait_for_a_file_wakes_when_it_comes_and_its_name_counts_as_outside_text() {
    let (w, _) = put_away(json!({"folder": "Inbox", "match": "*.pdf", "days": 3}), &[]);
    assert_eq!(w.wait.ends, START + 3 * DAY);
    assert!(w.wake(START + DAY, Some(&Event::file("Inbox", "Inbox/notes.txt", "/h/Inbox/notes.txt")), BANGKOK).is_none(), "not the file it waits for");
    let out = w.wake(START + DAY, Some(&Event::file("Inbox", "Inbox/invoice-7.pdf", "/h/Inbox/invoice-7.pdf")), BANGKOK).unwrap();
    assert!(out.text.contains("A file arrived: Inbox/invoice-7.pdf"));
    assert_eq!(out.marks, Some(microagent::Marks::both()));
}

#[test]
fn every_wait_ends_and_the_task_is_told_nothing_came() {
    let (w, mut model) = put_away(json!({"folder": "Inbox"}), &[done("Nothing came.")]);
    assert_eq!(w.wait.ends, START + 7 * DAY, "seven days when the model does not say");
    assert_eq!(w.wait.check(START + 7 * DAY, None), Woke::Ended);
    // A file that comes after the end date is too late.
    assert_eq!(w.wait.check(START + 8 * DAY, Some(&Event::file("Inbox", "Inbox/a.pdf", "/h/Inbox/a.pdf"))), Woke::Ended);
    let out = w.wake(START + 7 * DAY, None, BANGKOK).unwrap();
    let mut a = wake(&w, out);
    let mut prompts = vec![];
    let step = a.resume();
    until_other(&mut a, step, &mut model, &mut prompts);
    assert!(prompts[0].contains("reached its end date") && prompts[0].contains("nothing came"));
}

#[test]
fn a_wait_without_an_end_or_too_long_is_refused() {
    assert!(Wait::time(START, START).is_err());
    assert!(Wait::time(START + 31 * DAY, START).is_err());
    assert!(Wait::event(Watch::file("Inbox", "*"), START, START).is_err());
    assert!(Wait::event(Watch::file("Inbox", "*"), START, START + 31 * DAY).is_err());
    // The model is told, and the task does not wait.
    let mut model = Model::new(&[r#"{"plan":["wait"]}"#.to_owned(), call(WAIT, json!({"hours": 2000})), call(WAIT, json!({"hours": 2, "folder": "Inbox"})), done("ok")]);
    let mut a = agent();
    let mut prompts = vec![];
    let step = a.start("Wait", "");
    let end = until_other(&mut a, step, &mut model, &mut prompts);
    assert!(matches!(end, Step::Done(_)), "{end:?}");
    assert!(prompts.iter().any(|p| p.contains("at most 720")), "{prompts:?}");
    assert!(prompts.iter().any(|p| p.contains("not both")));
}
