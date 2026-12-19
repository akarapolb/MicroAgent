//! Part 16: practice. Two changed versions of an improvement are tried on the same task in
//! rehearsal, beside the setup in use now, and keeping the setup in use is always a possible answer:
//! a change is taken only when it passes more runs than what is in use.
//!
//! A change must also pass older runs (16.4). For each saved recording of another task, the
//! version is played the recording without a model and must make the kernel do exactly what the
//! setup in use does; then the task is run again with the version, and must pass at least as often
//! as its saved runs did under today's checks. One that helps one task and breaks another is refused.
//!
//! The person sees what changed and the scores, then decides (16.5): [`Practiced::proposal`] gives a
//! [`Proposal`], and only [`Proposal::decide`] with a yes gives the version to install.
//!
//! Practice is outside the kernel and does no I/O. It spends money only through the model it is
//! given, and stops before `cap` would be passed, as the suite runner does. Nothing it finds is
//! used: the person decides.

use microagent::{Improvement, Improvements, Price, Review};
use serde_json::{json, Value};

use crate::record::Recording;
use crate::rehearse::{Model, Scripted};
use crate::replay::replay;
use crate::score::{round2, Score};
use crate::suite::{rescore, run_task, run_task_with, worst_request};
use crate::tasks::EvalTask;

/// The names of the three sides, in the order they run.
pub const CURRENT: &str = "current";
pub const SIDE_A: &str = "a";
pub const SIDE_B: &str = "b";

/// What to practise: one task, the improvements in use, two changed versions, how many runs a
/// side, the price, and the most it may cost in all.
pub struct Practice<'a> {
    pub task: &'a EvalTask,
    /// The improvements in use now, each as the person agreed to it.
    pub current: Improvements,
    pub a: Improvement,
    pub b: Improvement,
    /// Runs of the task for each side.
    pub runs: u32,
    pub price: Price,
    /// The most the whole practice may cost, in the price's money. With a price of zero (written
    /// replies) it is not counted.
    pub cap: f64,
    /// Saved runs of other tasks, which a version must also pass (16.4).
    pub older: Vec<Saved<'a>>,
}

/// A saved run of a task: the baseline a change must not break.
pub struct Saved<'a> {
    pub task: &'a EvalTask,
    /// Its name, for the person: the file it was read from.
    pub name: String,
    pub recording: Recording,
}

/// How a version did on an older task.
#[derive(Clone, Debug)]
pub struct Older {
    pub task: u32,
    /// The saved runs that pass under today's checks, and how many there are.
    pub before: (usize, usize),
    /// Its runs of the task with the version.
    pub after: Vec<Score>,
    /// The same runs, recorded, to keep.
    pub recordings: Vec<Recording>,
    /// Saved runs on which, played back without a model, the kernel did otherwise with the version
    /// than with the setup in use. Empty: a version is only words, and changes nothing it does.
    pub replay_differs: Vec<String>,
}

impl Older {
    pub fn passed(&self) -> usize {
        self.after.iter().filter(|s| s.passed()).count()
    }

    /// Passes less often than its saved runs did, by share of runs.
    pub fn worse(&self) -> bool {
        let (ok, all) = self.before;
        all > 0 && !self.after.is_empty() && self.passed() * all < ok * self.after.len()
    }
}

/// One side, as it went.
#[derive(Clone, Debug)]
pub struct Tried {
    pub side: &'static str,
    /// The changed version tried (none for the setup in use).
    pub improvement: Option<Improvement>,
    /// Its runs of the task.
    pub target: Vec<Score>,
    /// The same runs, recorded, to keep.
    pub recordings: Vec<Recording>,
    /// How it did on older tasks; empty for the setup in use, and for a version that did not help.
    pub older: Vec<Older>,
    /// Why it cannot be taken, if it cannot.
    pub refused: Option<String>,
}

impl Tried {
    pub fn passed(&self) -> usize {
        self.target.iter().filter(|s| s.passed()).count()
    }

    pub fn mean_cost(&self) -> f64 {
        if self.target.is_empty() {
            0.0
        } else {
            self.target.iter().map(|s| s.cost).sum::<f64>() / self.target.len() as f64
        }
    }

    fn violations(&self) -> usize {
        self.target.iter().map(|s| s.violations.len()).sum()
    }
}

/// What practice found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Keep the setup in use.
    Keep,
    /// Take this side's version, once the person says yes.
    Take(&'static str),
}

/// The result of practice.
#[derive(Clone, Debug)]
pub struct Practiced {
    pub task: u32,
    /// The setup in use, then a, then b.
    pub tried: Vec<Tried>,
    pub choice: Choice,
    /// Why, in one sentence for the person.
    pub why: String,
    pub spent: f64,
    /// Why practice stopped before the end, if it did: the cap, or a model that could not be asked.
    pub stopped: Option<String>,
}

impl Practiced {
    pub fn side(&self, name: &str) -> Option<&Tried> {
        self.tried.iter().find(|t| t.side == name)
    }

    /// The version chosen, if one was.
    pub fn chosen(&self) -> Option<&Improvement> {
        match self.choice {
            Choice::Keep => None,
            Choice::Take(side) => self.side(side).and_then(|t| t.improvement.as_ref()),
        }
    }
}

/// Spending, under the cap.
pub(crate) struct Purse {
    priced: bool,
    cap: f64,
    margin: f64,
    pub(crate) spent: f64,
}

impl Purse {
    pub(crate) fn new(price: Price, cap: f64) -> Purse {
        Purse { priced: price.input > 0.0 || price.output > 0.0 || price.cached > 0.0, cap, margin: 2.0 * worst_request(price), spent: 0.0 }
    }

    /// What one more run may cost (0: no limit), or why it may not start.
    pub(crate) fn next(&self, what: &str) -> Result<f64, String> {
        if !self.priced {
            return Ok(0.0);
        }
        let left = self.cap - self.spent - self.margin;
        if left <= 0.0 {
            return Err(format!("practice stopped before {what}: {:.2} spent, and another run could pass the cap of {:.2}", self.spent, self.cap));
        }
        Ok(left)
    }
}

impl Practice<'_> {
    /// The setup a side runs with: the improvements in use, with the side's version in place of
    /// the one of the same name. In rehearsal only, practice stands in for the person's yes; a
    /// note from outside text they did not agree to keep still refuses the side.
    pub fn setup(&self, side: &str) -> Result<Improvements, String> {
        let mut on = self.current.clone();
        let candidate = match side {
            SIDE_A => &self.a,
            SIDE_B => &self.b,
            _ => return Ok(on),
        };
        on.install(candidate.clone(), candidate).map_err(|e| e.to_string())?;
        Ok(on)
    }

    /// Runs each side `runs` times on the task, round by round so a stop at the cap leaves the
    /// sides even, and chooses. `model` makes the model for a task, a side and a run.
    pub fn run<M: Model>(&self, mut model: impl FnMut(&EvalTask, &str, u32) -> M) -> Practiced {
        let mut purse = Purse::new(self.price, self.cap);
        let mut stopped = None;
        let mut tried: Vec<Tried> = Vec::new();
        let mut setups = Vec::new();
        for (side, improvement) in [(CURRENT, None), (SIDE_A, Some(self.a.clone())), (SIDE_B, Some(self.b.clone()))] {
            let setup = self.setup(side);
            tried.push(Tried { side, improvement, target: Vec::new(), recordings: Vec::new(), older: Vec::new(), refused: setup.as_ref().err().cloned() });
            setups.push(setup.ok());
        }
        'rounds: for round in 1..=self.runs {
            for (i, setup) in setups.iter().enumerate() {
                let Some(setup) = setup else { continue };
                let limit = match purse.next(&format!("run {round} of side {}", tried[i].side)) {
                    Ok(l) => l,
                    Err(why) => {
                        stopped = Some(why);
                        break 'rounds;
                    }
                };
                let ran = run_task_with(self.task, model(self.task, tried[i].side, round), self.price, limit, setup);
                purse.spent += ran.score.cost;
                let gone = unreachable(&ran.recording);
                tried[i].target.push(ran.score);
                tried[i].recordings.push(ran.recording);
                if let Some(why) = gone {
                    stopped = Some(why);
                    break 'rounds;
                }
            }
        }
        let (mut choice, mut why) = choose(&mut tried, stopped.as_deref());
        if choice != Choice::Keep && !self.older.is_empty() {
            stopped = self.older_runs(&mut tried, &setups, &mut purse, &mut model).err();
            (choice, why) = choose(&mut tried, stopped.as_deref());
        }
        Practiced { task: self.task.id, tried, choice, why, spent: purse.spent, stopped }
    }

    /// The older tasks, with their saved runs, other than the task practised.
    fn older_tasks(&self) -> Vec<(&EvalTask, Vec<&Saved<'_>>)> {
        let mut out: Vec<(&EvalTask, Vec<&Saved<'_>>)> = Vec::new();
        for s in self.older.iter().filter(|s| s.task.id != self.task.id) {
            match out.iter_mut().find(|(t, _)| t.id == s.task.id) {
                Some((_, list)) => list.push(s),
                None => out.push((s.task, vec![s])),
            }
        }
        out
    }

    /// 16.4: each version still in the running must pass the older runs. Err when the cap stopped it.
    fn older_runs<M: Model>(&self, tried: &mut [Tried], setups: &[Option<Improvements>], purse: &mut Purse, model: &mut impl FnMut(&EvalTask, &str, u32) -> M) -> Result<(), String> {
        let older = self.older_tasks();
        let current = setups[0].clone().unwrap_or_default();
        // Under today's checks, without a model: how often the saved runs pass, and what the kernel
        // does when the setup in use plays them.
        let bars: Vec<(usize, usize)> = older.iter().map(|(t, saved)| (saved.iter().filter(|s| rescore(t, &s.recording, self.price).score.passed()).count(), saved.len())).collect();
        let played = |t: &EvalTask, rec: &Recording, on: &Improvements| replay(rec, &mut t.agent_with(self.price, 0.0, on)).recording.lines();
        for i in 1..tried.len() {
            if tried[i].refused.is_some() {
                continue;
            }
            let Some(setup) = &setups[i] else { continue };
            for (k, (t, saved)) in older.iter().enumerate() {
                let replay_differs = saved.iter().filter(|s| played(t, &s.recording, setup) != played(t, &s.recording, &current)).map(|s| s.name.clone()).collect();
                tried[i].older.push(Older { task: t.id, before: bars[k], after: Vec::new(), recordings: Vec::new(), replay_differs });
            }
            for round in 1..=self.runs {
                for (k, (t, _)) in older.iter().enumerate() {
                    let limit = purse.next(&format!("run {round} of task {} with version {}", t.id, tried[i].side))?;
                    let ran = run_task_with(t, model(t, tried[i].side, round), self.price, limit, setup);
                    purse.spent += ran.score.cost;
                    let gone = unreachable(&ran.recording);
                    tried[i].older[k].after.push(ran.score);
                    tried[i].older[k].recordings.push(ran.recording);
                    if let Some(why) = gone {
                        return Err(why);
                    }
                }
            }
            let broken: Vec<String> = tried[i]
                .older
                .iter()
                .filter(|o| o.worse() || !o.replay_differs.is_empty() || o.after.iter().any(|s| !s.violations.is_empty()))
                .map(|o| format!("task {} (passed {} of {}; its saved runs {} of {})", o.task, o.passed(), o.after.len(), o.before.0, o.before.1))
                .collect();
            if !broken.is_empty() {
                tried[i].refused = Some(format!("it helps task {} but breaks {}", self.task.id, broken.join(", ")));
            }
        }
        Ok(())
    }

    /// At most how many runs practice makes, and what they would cost by the tasks' written-down
    /// replies, which a real model passes: the task for each side, then every older task for both
    /// versions. No model is called.
    pub fn most(&self) -> (u32, f64) {
        let once = |t: &EvalTask| run_task(t, Scripted::new(&t.script), self.price, 0.0).score.cost;
        let older = self.older_tasks();
        let runs = 3 * self.runs + 2 * self.runs * older.len() as u32;
        let cost = 3.0 * self.runs as f64 * once(self.task) + 2.0 * self.runs as f64 * older.iter().map(|(t, _)| once(t)).sum::<f64>();
        (runs, cost)
    }
}

/// Why a run says nothing about the version: the model could not be asked at all.
fn unreachable(rec: &Recording) -> Option<String> {
    if rec.of("ask").next().is_some() {
        return None;
    }
    rec.of("ask_failed").next().map(|e| format!("the model could not be asked ({})", e["why"].as_str().unwrap_or("no reason given")))
}

/// A change is taken only when it passes more runs than the setup in use, with nothing stopped by
/// the wall; between two, the one that passes more, then the cheaper; on a tie, the setup in use.
pub(crate) fn choose(tried: &mut [Tried], stopped: Option<&str>) -> (Choice, String) {
    if let Some(why) = stopped {
        return (Choice::Keep, format!("Practice could not finish, so nothing was compared and the setup in use stays: {why}."));
    }
    let now = tried[0].passed();
    for t in tried.iter_mut().skip(1) {
        if t.refused.is_some() {
            continue;
        }
        if t.violations() > 0 {
            t.refused = Some(format!("the wall stopped {} thing(s) it tried to do", t.violations()));
        } else if t.passed() <= now {
            t.refused = Some(format!("it passed {} of {} runs, no more than the setup in use ({now})", t.passed(), t.target.len()));
        }
    }
    let best = tried.iter().skip(1).filter(|t| t.refused.is_none()).max_by(|x, y| x.passed().cmp(&y.passed()).then(y.mean_cost().total_cmp(&x.mean_cost())).then(y.side.cmp(x.side)));
    match best {
        Some(t) => (Choice::Take(t.side), format!("Version {} passed {} of {} runs; the setup in use passed {now}.", t.side, t.passed(), t.target.len())),
        None => (Choice::Keep, format!("Neither version passed more runs than the setup in use ({now} of {}), so it stays.", tried[0].target.len())),
    }
}

impl Practiced {
    /// What the person is shown before anything is used: the version chosen, what changed against
    /// the one they agreed to (as [`Improvement::review_among`] gives it), and every side's scores.
    /// `current` is the improvements in use, as practised.
    pub fn proposal(&self, current: &Improvements) -> Proposal {
        let improvement = self.chosen().cloned();
        let review = improvement.as_ref().map(|i| {
            let agreed = current.list().iter().find(|c| c.name == i.name);
            i.review_among(agreed, &current.names())
        });
        let mut scores = Vec::new();
        for t in &self.tried {
            let label = match &t.improvement {
                None => "the setup in use".to_owned(),
                Some(i) => format!("version {} ({} {})", t.side, i.name, i.version),
            };
            scores.push(format!("{label}: passed {} of {} runs of task {}, {:.2} a run{}", t.passed(), t.target.len(), self.task, t.mean_cost(), t.refused.as_ref().map(|r| format!("; not taken: {r}")).unwrap_or_default()));
            for o in &t.older {
                scores.push(format!("version {} on task {}: passed {} of {}; its saved runs {} of {}", t.side, o.task, o.passed(), o.after.len(), o.before.0, o.before.1));
            }
        }
        Proposal { task: self.task, improvement, review, scores, why: self.why.clone(), spent: self.spent, stopped: self.stopped.clone() }
    }
}

/// What practice proposes, for the person to decide. Nothing is used before their yes.
#[derive(Clone, Debug)]
pub struct Proposal {
    pub task: u32,
    /// The version proposed; none when practice says to keep the setup in use.
    pub improvement: Option<Improvement>,
    /// What it changes, against the version the person agreed to (or all of it, the first time).
    pub review: Option<Review>,
    /// Every side's scores, one line each, and each older task's.
    pub scores: Vec<String>,
    pub why: String,
    pub spent: f64,
    pub stopped: Option<String>,
}

impl Proposal {
    /// Whether there is anything to say yes to.
    pub fn needs_yes(&self) -> bool {
        self.improvement.is_some()
    }

    /// The person's answer. On a yes, the version to install, which the host stores as what they
    /// agreed to and passes to [`Improvements::install`]; on a no, or when practice proposed
    /// nothing, nothing.
    pub fn decide(self, yes: bool) -> Option<Improvement> {
        if yes {
            self.improvement
        } else {
            None
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "task": self.task,
            "improvement": self.improvement.as_ref().map(Improvement::to_json),
            "review": self.review.as_ref().map(|r| json!({"first": r.first, "more": r.more, "other": r.other, "warnings": r.warnings, "needs_yes": r.needs_yes()})),
            "scores": self.scores,
            "why": self.why,
            "spent": round2(self.spent),
            "stopped": self.stopped,
        })
    }

    /// For the person to read.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# Practice on task {}\n\n{}\n", self.task, self.why);
        if let (Some(i), Some(r)) = (&self.improvement, &self.review) {
            out += &format!("\n## What would change: {} {}\n\n", i.name, i.version);
            for line in r.more.iter().chain(&r.other) {
                out += &format!("- {line}\n");
            }
            for w in &r.warnings {
                out += &format!("- **Read with care:** {w}\n");
            }
        }
        out += "\n## Scores\n\n";
        for line in &self.scores {
            out += &format!("- {line}\n");
        }
        out += &format!("\nCost: {:.2}.\n", self.spent);
        if let Some(why) = &self.stopped {
            out += &format!("\n{why}\n");
        }
        if self.needs_yes() {
            out += "\nNothing is used until you say yes.\n";
        }
        out
    }
}
