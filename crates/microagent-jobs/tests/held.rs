//! Step 11.4: nobody there. The ask is held, the run waits, and the yes comes a day later.

mod common;

use common::fake::{folders, FakeDisk};
use common::{alone, call, done, no_tools, Model, BANGKOK, START};
use microagent::{Agent, Answer, Config, Effect, Extension, Reopen, Rules, Step};
use microagent_files::Files;
use microagent_jobs::{nobody_there, Book, Check, Held, Job, Why, DAY, HOUR};
use serde_json::json;

fn job() -> Job {
    Job::from_json(
        &json!({
            "id": "tidy", "task": "Tidy Docs every morning", "when": {"daily": [9, 0]},
            "may": [{"extension": "files", "place": "/home/dana/Docs", "effects": ["change"]}],
            "made": START - DAY, "ends": START + 30 * DAY,
        })
        .to_string(),
    )
    .unwrap()
}

fn exts() -> Vec<Box<dyn Extension>> {
    vec![Box::new(Files::new(folders()))]
}

fn disk() -> FakeDisk {
    FakeDisk::new().file("/home/dana/Docs/plan.txt", "Buy ink.\n").file("/home/dana/Docs/old.txt", "last year\n")
}

fn script() -> Model {
    Model::new(&[
        call("files_read", json!({"path": "Docs/plan.txt"})),
        call("files_edit", json!({"path": "Docs/plan.txt", "old": "ink", "new": "paper"})),
        call("files_delete", json!({"path": "Docs/old.txt"})),
        done("Tidied."),
    ])
}

/// Starts the 09:00 run and drives it alone until it needs the person.
fn first_run(book: &mut Book, d: &mut FakeDisk, model: &mut Model) -> (Held, Step) {
    let job = job();
    assert_eq!(book.begin(&job, START, BANGKOK, None), Ok(1));
    let mut a = job.agent(Config::default(), vec![], exts(), Rules::default()).unwrap();
    let step = a.begin(job.input(None));
    let step = alone(&mut a, step, d, model, &mut vec![], &mut no_tools);
    let held = Held::new(&job, &a, &step, START + HOUR).expect("the delete needs the person");
    book.hold(&job.id, START + HOUR);
    (held, step)
}

#[test]
fn the_ask_is_held_and_the_yes_comes_a_day_later() {
    let job = job();
    let mut book = Book::new();
    let mut d = disk();
    let mut model = script();
    let (held, step) = first_run(&mut book, &mut d, &mut model);
    let q = match step {
        Step::Approve(q) => q,
        other => panic!("{other:?}"),
    };
    assert_eq!(q.judged.judgement.effects, vec![Effect::Delete], "{q:#?}");
    assert!(held.ask.contains("Delete \"Docs/old.txt\"") && held.ask.contains("(/home/dana/Docs)"), "{}", held.ask);
    // The edit the job may do went ahead; the delete did not.
    assert_eq!(d.text("/home/dana/Docs/plan.txt").as_deref(), Some("Buy paper.\n"));
    assert!(d.text("/home/dana/Docs/old.txt").is_some());
    // Stored as text, as the host keeps it while the app is closed.
    let held = Held::from_json(&held.to_json()).unwrap();
    let book_text = book.to_json();

    // The next morning: the job does not start again while its ask waits.
    let mut book = Book::from_json(&book_text).unwrap();
    let next = START + DAY + 10 * HOUR;
    assert_eq!(book.check(&job, next, BANGKOK, None), Check::Wait(Why::Held));
    assert!(!held.lapsed(next));

    // The person comes back and says yes.
    let mut a = Agent::open(job.config(Config::default()), vec![], &held.snapshot, Reopen::new(exts()).always(job.may.clone()).sealed(true).latest(held.revision)).unwrap();
    let q2 = match a.resume() {
        Step::Approve(q2) => q2,
        other => panic!("the same ask after opening: {other:?}"),
    };
    assert_eq!(q2.id, q.id);
    book.answered(&job.id);
    let step = a.decide(q2.id, Answer::Once).unwrap();
    let end = alone(&mut a, step, &mut d, &mut model, &mut vec![], &mut no_tools);
    assert!(matches!(&end, Step::Done(o) if o.summary == "Tidied."), "{end:?}");
    book.end(&job.id);
    assert!(d.text("/home/dana/Docs/old.txt").is_none());
    assert_eq!(d.ran.iter().filter(|(t, _)| t == "files_delete").count(), 1, "deleted once");
    assert_eq!(d.ran.iter().filter(|(t, _)| t == "files_edit").count(), 1, "the edit was not done again");
    // Today's 09:00 passed while the run waited: missed, so skipped (step 11.6), never stacked.
    assert_eq!(book.check(&job, next, BANGKOK, None), Check::Skip);
}

#[test]
fn an_ask_nobody_answers_lapses_and_nothing_is_done() {
    let job = job();
    let mut book = Book::new();
    let mut d = disk();
    let mut model = script();
    let (held, _) = first_run(&mut book, &mut d, &mut model);
    assert_eq!(held.until, START + HOUR + 3 * DAY, "three days by default");
    assert!(held.lapsed(START + HOUR + 3 * DAY));
    let mut a = Agent::open(job.config(Config::default()), vec![], &held.snapshot, Reopen::new(exts()).always(job.may.clone()).sealed(true).latest(held.revision)).unwrap();
    assert!(matches!(a.stop(), Step::Done(_)));
    book.end(&job.id);
    assert!(d.text("/home/dana/Docs/old.txt").is_some(), "never deleted");
    assert_eq!(book.state(&job.id).running, None);
}

#[test]
fn every_step_that_needs_the_person_is_held() {
    // A plan: a host that forgot Job::config still never approves one by itself.
    let mut a = Agent::new(Config::default(), vec![]).with_extensions(exts(), Rules::default(), vec![]).unwrap();
    let mut model = Model::new(&[r#"{"plan":["look"]}"#]);
    let step = a.start("Tidy", "");
    let step = alone(&mut a, step, &mut disk(), &mut model, &mut vec![], &mut no_tools);
    assert!(matches!(step, Step::Plan(_)) && nobody_there(&step).unwrap().contains("- look"));
    // A host tool that asks.
    let tools = vec![microagent::Tool::new("post", "Posts a note").arg("text", microagent::Kind::Text, "The note").risk(microagent::Risk::Outside)];
    let mut a = job().agent(Config::default(), tools, exts(), Rules::default()).unwrap();
    let mut model = Model::new(&[call("post", json!({"text": "hi"}))]);
    let step = a.begin(job().input(None));
    let mut ran = false;
    let step = alone(&mut a, step, &mut disk(), &mut model, &mut vec![], &mut |_| {
        ran = true;
        microagent::ToolOutput::ok("posted")
    });
    assert!(matches!(&step, Step::Run(c) if c.ask), "{step:?}");
    assert!(nobody_there(&step).is_some());
    assert!(!ran);
    // Finishing, asking the model and giving facts need nobody.
    assert!(nobody_there(&Step::Done(match a.stop() {
        Step::Done(o) => o,
        other => panic!("{other:?}"),
    }))
    .is_none());
}
