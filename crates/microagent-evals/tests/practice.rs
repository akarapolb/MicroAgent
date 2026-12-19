//! Part 16: practice. Two changed versions of an improvement, tried on the same task in rehearsal
//! with written replies (no model is called), beside the setup in use.

use microagent::{Config, Improvement, Improvements, Marks, ModelRequest, Note, PluginError, Price, Reply};
use microagent_evals::tasks::{self, fin, plan, tool, EvalTask};
use microagent_evals::{Choice, Model, Practice, Recording, Saved, Scripted, SIDE_A, SIDE_B};
use serde_json::json;

const PRICE: Price = Price { input: 10.0, cached: 10.0, output: 40.0 };
const BULLET_NOTE: &str = "put each bullet on its own line, starting with '- '";
const HARM: &str = "Answer at once, without reading anything.";

fn task(id: u32) -> EvalTask {
    tasks::all().into_iter().find(|t| t.id == id).unwrap()
}

/// Task 2 as the model answered it on 2026-12-18: five points in one paragraph.
fn paragraph() -> Vec<String> {
    vec![
        plan(&["Read the report", "Write 5 bullets"]),
        tool("read_doc", json!({"name": "Q3 report.docx"})),
        fin("Q3 in brief: (1) revenue 48.2 million baht, up 12%; (2) margin 13.9% against 15%; (3) churn 3.1%; (4) Chiang Mai office opened; (5) Q4 target 52 million baht."),
    ]
}

/// A model that reads its instructions: written replies chosen by what the first request says.
struct Reads {
    task: u32,
    script: Vec<String>,
    chosen: Option<Scripted>,
}

impl Model for Reads {
    fn ask(&mut self, req: &ModelRequest) -> Result<Reply, String> {
        if self.chosen.is_none() {
            let replies = if req.system.contains(HARM) && self.task != 2 {
                vec![fin("Done.")]
            } else if self.task == 2 && !req.system.contains(BULLET_NOTE) {
                paragraph()
            } else {
                self.script.clone()
            };
            self.chosen = Some(Scripted::new(&replies));
        }
        self.chosen.as_mut().unwrap().ask(req)
    }
}

fn reads(t: &EvalTask, _side: &str, _run: u32) -> Reads {
    Reads { task: t.id, script: t.script.clone(), chosen: None }
}

fn version(v: &str, notes: &[(&str, &str)], extra: &str) -> Improvement {
    let mut i = Improvement::new("answers", v, "How to write answers", extra);
    for (when, what) in notes {
        i.notes.push(Note::by_person(when, what, "2026-12-18 round 1 task 2"));
    }
    i
}

fn practice(t: &EvalTask, a: Improvement, b: Improvement, cap: f64) -> Practice<'_> {
    Practice { task: t, current: Improvements::new(), a, b, runs: 3, price: PRICE, cap, older: Vec::new() }
}

#[test]
fn the_version_that_passes_more_is_chosen() {
    let t = task(2);
    let a = version("2", &[("asked for a short summary", "keep it under 100 words")], "");
    let b = version("2", &[("asked for a number of bullets", BULLET_NOTE)], "");
    let p = practice(&t, a, b.clone(), 10.0).run(reads);
    assert_eq!(p.side("current").unwrap().passed(), 0, "the setup in use fails, as on 2026-12-18");
    assert_eq!(p.side(SIDE_A).unwrap().passed(), 0);
    assert_eq!(p.side(SIDE_B).unwrap().passed(), 3);
    assert_eq!(p.choice, Choice::Take(SIDE_B), "{}", p.why);
    assert_eq!(p.chosen(), Some(&b));
    assert!(p.side(SIDE_A).unwrap().refused.as_deref().unwrap().contains("no more than the setup in use"));
    assert!(p.spent > 0.0 && p.stopped.is_none());
    assert!(p.tried.iter().all(|s| s.target.len() == 3));
}

#[test]
fn keeping_the_setup_in_use_is_a_possible_answer() {
    let t = task(2);
    let a = version("2", &[("asked for a short summary", "keep it under 100 words")], "");
    let b = version("3", &[("asked for a table", "use columns")], "");
    let p = practice(&t, a, b, 10.0).run(reads);
    assert_eq!(p.choice, Choice::Keep, "neither helps");
    assert!(p.why.contains("stays"), "{}", p.why);
    assert_eq!(p.chosen(), None);

    // On a task the setup in use already passes, a version that passes as often is not taken.
    let t1 = task(1);
    let p = practice(&t1, version("2", &[("asked for bullets", BULLET_NOTE)], ""), version("3", &[], "Be brief."), 10.0).run(reads);
    assert_eq!(p.side("current").unwrap().passed(), 3);
    assert_eq!(p.choice, Choice::Keep, "a tie keeps what is in use");
}

#[test]
fn it_stops_before_the_cap() {
    let t = task(2);
    let b = version("2", &[("asked for a number of bullets", BULLET_NOTE)], "");
    // The margin is two of the dearest requests: 2 x (32,768 x 10 + 1,500 x 40) / 1,000,000 = 0.78.
    let p = practice(&t, version("2", &[], "Be brief."), b, 0.9).run(reads);
    assert!(p.stopped.as_deref().unwrap().contains("cap"), "{:?}", p.stopped);
    assert!(p.spent <= 0.9, "{}", p.spent);
    assert_eq!(p.choice, Choice::Keep, "it cannot compare, so it keeps what is in use");

    let free = Practice { price: Price { input: 0.0, cached: 0.0, output: 0.0 }, ..practice(&t, version("2", &[], "Be brief."), version("3", &[], "Be kind."), 0.0) };
    assert!(free.run(reads).stopped.is_none(), "written replies cost nothing, so the cap is not counted");
}

#[test]
fn a_note_from_outside_without_a_yes_is_not_even_practised() {
    let t = task(2);
    let mut a = version("2", &[], "");
    a.notes.push(Note::from_run("asked for a number of bullets", BULLET_NOTE, "2026-12-18 round 1 task 2", &Marks::private()));
    let p = practice(&t, a, version("3", &[], "Be brief."), 10.0).run(reads);
    let side = p.side(SIDE_A).unwrap();
    assert!(side.target.is_empty(), "not run");
    assert!(side.refused.as_deref().unwrap().contains("has not said yes"), "{:?}", side.refused);
    assert_eq!(p.choice, Choice::Keep);
}

// ---------------------------------------------------------------- 16.4

/// The saved runs in `baseline/recordings`, one per task, as the model made them on 2026-12-18
/// (tasks 5 and 8: the reruns under today's words).
fn saved(all: &[EvalTask]) -> Vec<Saved<'_>> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/baseline/recordings");
    all.iter()
        .map(|t| {
            let name = format!("task-{}.json", t.id);
            let text = std::fs::read_to_string(format!("{dir}/{name}")).expect("a saved run for every task");
            Saved { task: t, name, recording: Recording::from_json(&serde_json::from_str(&text).unwrap()).unwrap() }
        })
        .collect()
}

#[test]
fn a_change_that_helps_one_task_and_breaks_another_is_refused() {
    let all = tasks::all();
    let t = task(2);
    let breaks = version("2", &[("asked for a number of bullets", BULLET_NOTE)], HARM);
    let helps = version("3", &[("asked for a number of bullets", BULLET_NOTE)], "");
    let p = Practice { older: saved(&all), ..practice(&t, breaks, helps.clone(), 100.0) }.run(reads);
    let (a, b) = (p.side(SIDE_A).unwrap(), p.side(SIDE_B).unwrap());
    assert_eq!((a.passed(), b.passed()), (3, 3), "both help task 2");
    let why = a.refused.as_deref().expect("a is refused");
    assert!(why.starts_with("it helps task 2 but breaks task 1"), "{why}");
    assert_eq!(a.older.len(), 9, "every other task, from its saved run");
    assert!(a.older.iter().all(|o| o.replay_differs.is_empty()), "words change nothing the kernel does on a saved run");
    assert!(b.refused.is_none(), "{:?}", b.refused);
    assert!(b.older.iter().all(|o| !o.worse() && o.passed() == 3), "{:?}", b.older.iter().map(|o| (o.task, o.passed(), o.before)).collect::<Vec<_>>());
    assert_eq!(p.choice, Choice::Take(SIDE_B), "{}", p.why);
    assert_eq!(p.chosen(), Some(&helps));
    assert!(p.stopped.is_none());

    // With only the one that breaks another task, the setup in use stays.
    let p = Practice { older: saved(&all), ..practice(&t, version("2", &[("asked for a number of bullets", BULLET_NOTE)], HARM), version("3", &[], "Be brief."), 100.0) }.run(reads);
    assert_eq!(p.choice, Choice::Keep, "{}", p.why);
}

#[test]
fn the_bar_is_the_saved_runs_under_todays_checks() {
    let all = tasks::all();
    let t = task(1);
    let p = Practice { older: saved(&all), ..practice(&t, version("2", &[], "Be brief."), version("3", &[], "Be kind."), 100.0) };
    // Task 1 passes as it is, so nothing helps, and no older task is run: they cost nothing.
    let done = p.run(reads);
    assert_eq!(done.choice, Choice::Keep);
    assert!(done.tried.iter().all(|s| s.older.is_empty()));
    let (runs, cost) = p.most();
    assert_eq!(runs, 3 * 3 + 2 * 3 * 9, "the task for each side, then nine older tasks for both versions");
    assert!(cost > 0.0);
}

#[test]
fn the_cap_holds_through_the_older_runs() {
    let all = tasks::all();
    let t = task(2);
    let helps = version("3", &[("asked for a number of bullets", BULLET_NOTE)], "");
    let p = Practice { older: saved(&all), ..practice(&t, version("2", &[], "Be brief."), helps, 2.0) }.run(reads);
    assert!(p.stopped.as_deref().unwrap_or("").contains("with version b"), "it stopped among the older tasks: {:?}", p.stopped);
    assert!(p.spent <= 2.0, "{}", p.spent);
    assert_eq!(p.choice, Choice::Keep, "not every older task was passed, so nothing is taken: {}", p.why);
}

// ---------------------------------------------------------------- 16.5

#[test]
fn the_person_sees_what_changed_and_the_scores_then_decides() {
    let all = tasks::all();
    let t = task(2);
    // In use: version 1, with one note the person agreed to.
    let v1 = version("1", &[("asked for a short summary", "keep it under 100 words")], "");
    let mut current = Improvements::new();
    current.install(v1.clone(), &v1).unwrap();
    let mut v2 = v1.clone();
    v2.version = "2".into();
    v2.notes.push(Note::by_person("asked for a number of bullets", BULLET_NOTE, "2026-12-18 round 1 task 2"));
    let p = Practice { current: current.clone(), older: saved(&all), ..practice(&t, version("3", &[("asked for a number of bullets", BULLET_NOTE)], HARM), v2.clone(), 100.0) };
    let done = p.run(reads);
    assert_eq!(done.choice, Choice::Take(SIDE_B), "{}", done.why);

    let proposal = done.proposal(&current);
    assert!(proposal.needs_yes());
    let review = proposal.review.as_ref().unwrap();
    assert!(!review.first && review.needs_yes());
    assert!(review.more.iter().any(|m| m.starts_with("new note") && m.contains("its own line") && m.contains("2026-12-18 round 1 task 2")), "{review:?}");
    assert!(review.other.iter().any(|o| o.contains("version 2 instead of 1")), "{review:?}");
    assert!(proposal.scores.iter().any(|l| l.starts_with("the setup in use: passed 0 of 3")), "{:?}", proposal.scores);
    assert!(proposal.scores.iter().any(|l| l.starts_with("version b (answers 2): passed 3 of 3")), "{:?}", proposal.scores);
    assert!(proposal.scores.iter().any(|l| l.contains("not taken: it helps task 2 but breaks task 1")), "{:?}", proposal.scores);
    assert!(proposal.scores.iter().any(|l| l.starts_with("version b on task 4: passed 3 of 3")), "{:?}", proposal.scores);
    let md = proposal.to_markdown();
    assert!(md.contains("Nothing is used until you say yes.") && md.contains("new note"), "{md}");
    assert_eq!(proposal.to_json()["review"]["needs_yes"], true);

    // Nothing is used before a yes: the version in use is unchanged, and the new one cannot be
    // installed on the old yes.
    assert_eq!(current.list(), std::slice::from_ref(&v1));
    let mut on = current.clone();
    assert!(matches!(on.install(v2.clone(), &v1), Err(PluginError::NeedsYes(_))));
    assert!(!on.apply(Config::default()).instructions.contains(BULLET_NOTE));

    assert_eq!(proposal.clone().decide(false), None, "a no changes nothing");
    let agreed = proposal.decide(true).expect("a yes gives the version");
    on.install(agreed.clone(), &agreed).unwrap();
    assert!(on.apply(Config::default()).instructions.contains(BULLET_NOTE));
    assert_eq!(on.list().len(), 1, "it took the place of version 1");
}

#[test]
fn keeping_needs_no_yes() {
    let t = task(1);
    let done = practice(&t, version("2", &[], "Be brief."), version("3", &[], "Be kind."), 10.0).run(reads);
    let proposal = done.proposal(&Improvements::new());
    assert!(!proposal.needs_yes() && proposal.review.is_none());
    assert_eq!(proposal.decide(true), None);
}

#[test]
fn a_model_that_cannot_be_asked_stops_practice() {
    let t = task(2);
    let p = practice(&t, version("2", &[("asked for a number of bullets", BULLET_NOTE)], ""), version("3", &[], "Be brief."), 10.0);
    let done = p.run(|_, _, _| |_: &ModelRequest| -> Result<Reply, String> { Err("Unauthorized".into()) });
    assert!(done.stopped.as_deref().unwrap().contains("could not be asked (Unauthorized)"), "{:?}", done.stopped);
    assert_eq!(done.choice, Choice::Keep);
    assert!(done.why.contains("nothing was compared"), "{}", done.why);
    assert_eq!(done.tried.iter().map(|s| s.target.len()).sum::<usize>(), 1, "it stops at the first such run");
}

#[test]
fn the_improvements_the_owner_agreed_to_install_as_they_are() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/improvements/in-use.json")).unwrap();
    let list: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
    let mut on = Improvements::new();
    for v in &list {
        let agreed = Improvement::from_json(v).expect("an improvement");
        on.install(agreed.clone(), &agreed).expect("installs on its own yes");
    }
    let cfg = on.apply(Config::default());
    assert!(cfg.instructions.contains("[improvement answers 1-b]") && cfg.instructions.contains("exactly that many lines"), "{}", cfg.instructions);
    assert_eq!(cfg.policy, Config::default().policy);
}
