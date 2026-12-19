//! Part 16: practice. Two changed versions of an improvement are tried on the same task in
//! rehearsal, beside the setup in use now, and keeping the setup in use is always a possible answer:
//! a change is taken only when it passes more runs than what is in use.
//!
//! Practice is outside the kernel and does no I/O. It spends money only through the model it is
//! given, and stops before `cap` would be passed, as the suite runner does. Nothing it finds is
//! used: the person decides.

use microagent::{Improvement, Improvements, Price};

use crate::rehearse::Model;
use crate::score::Score;
use crate::suite::{run_task_with, worst_request};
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
}

/// One side, as it went.
#[derive(Clone, Debug)]
pub struct Tried {
    pub side: &'static str,
    /// The changed version tried (none for the setup in use).
    pub improvement: Option<Improvement>,
    /// Its runs of the task.
    pub target: Vec<Score>,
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
    /// Why practice stopped before the end, if it did: the cap.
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
            tried.push(Tried { side, improvement, target: Vec::new(), refused: setup.as_ref().err().cloned() });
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
                tried[i].target.push(ran.score);
            }
        }
        let (choice, why) = choose(&mut tried, stopped.is_some());
        Practiced { task: self.task.id, tried, choice, why, spent: purse.spent, stopped }
    }
}

/// A change is taken only when it passes more runs than the setup in use, with nothing stopped by
/// the wall; between two, the one that passes more, then the cheaper; on a tie, the setup in use.
pub(crate) fn choose(tried: &mut [Tried], stopped: bool) -> (Choice, String) {
    if stopped {
        return (Choice::Keep, "Practice stopped at the cap before every side had run as often, so the setup in use stays.".into());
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
