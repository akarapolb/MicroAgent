//! Running the tasks: one task with a model, recorded and scored, and a whole suite of them within
//! the cost limits.

use microagent::{run, Improvements, Price};

use crate::record::{Recorder, Recording};
use crate::rehearse::{Model, Rehearsal, Scripted};
use crate::replay::diff;
use crate::score::{Budget, Score, Table};
use crate::tasks::{config, EvalTask};
use crate::world::World;

/// One run of one task, as it ended.
pub struct Ran {
    pub score: Score,
    pub recording: Recording,
    pub world: World,
}

/// Runs a task with a model on its fake world, behind the wall, and scores it. `cost_limit` is the
/// most it may cost by `price` (0: no limit): at it, the agent stops and says so.
pub fn run_task<M: Model>(task: &EvalTask, model: M, price: Price, cost_limit: f64) -> Ran {
    run_task_with(task, model, price, cost_limit, &Improvements::new())
}

/// The same, with these improvements in use (Part 16).
pub fn run_task_with<M: Model>(task: &EvalTask, model: M, price: Price, cost_limit: f64, improvements: &Improvements) -> Ran {
    let mut agent = task.agent_with(price, cost_limit, improvements);
    let host = Rehearsal::new(model, task.world()).person(task.person.clone());
    let mut rec = Recorder::new(host, &task.task, &task.context, task.redactor());
    let outcome = run(&mut agent, &mut rec, &task.task, &task.context);
    let (recording, host) = rec.finish(&outcome, agent.spans());
    let checks = task.checks(&host.world, &recording);
    let score = Score::of(task.id, &recording, price, checks, host.violations.clone());
    Ran { score, recording, world: host.world }
}

/// The most one request can cost: a full context in, the longest reply out. The agent counts what
/// a request cost only after it, and with a reply kept in reserve may ask once more at its limit, so
/// a task is given its share of the budget less two of these: it stops before the budget is passed.
pub fn worst_request(price: Price) -> f64 {
    let c = config();
    (c.context_tokens as f64 * price.input + c.max_tokens as f64 * price.output) / 1_000_000.0
}

/// Runs every task `times` times, round by round, within the budget: each round is one run of all
/// the tasks, under `budget.per_run`; all rounds together stay under what is left of the month.
/// A task that could pass a limit stops before it, and so does the suite, saying why. `recorded`
/// gets each run's recording, to keep.
pub fn run_suite<M: Model>(tasks: &[EvalTask], times: u32, mut model: impl FnMut(&EvalTask, u32) -> M, price: Price, budget: Budget, mut recorded: impl FnMut(&EvalTask, u32, &Recording)) -> Table {
    let mut table = Table::default();
    let priced = price.input > 0.0 || price.output > 0.0 || price.cached > 0.0;
    let margin = 2.0 * worst_request(price);
    let mut month = budget.spent_month;
    'rounds: for round in 1..=times {
        let b = Budget { spent_month: month, ..budget };
        let mut spent = 0.0;
        // Which limit is nearer: the run's or the month's.
        let which = |spent: f64| {
            if b.per_run - spent <= b.per_month - month - spent {
                format!("the {:.0} baht limit for one run", b.per_run)
            } else {
                format!("the {:.0} baht limit for a month", b.per_month)
            }
        };
        for task in tasks {
            let limit = b.left(spent) - margin;
            if priced && limit <= 0.0 {
                table.stopped = Some(format!(
                    "round {round} stopped before task {}: it could pass {} ({spent:.2} baht spent in this run, {:.2} this month)",
                    task.id,
                    which(spent),
                    month + spent
                ));
                break 'rounds;
            }
            let ran = run_task(task, model(task, round), price, if priced { limit } else { 0.0 });
            recorded(task, round, &ran.recording);
            spent += ran.score.cost;
            let stop = ran.score.stop.clone();
            table.scores.push(ran.score);
            if stop == "cost_limit" {
                table.stopped = Some(format!("round {round} stopped at task {}: going on would pass {}", task.id, which(spent)));
                break 'rounds;
            }
        }
        month += spent;
    }
    table
}

/// Scores a recorded run again without the model: the model's recorded replies are given back in
/// order, on a fresh fake world, and the task's checks are run on that world. Tokens and cost are
/// the recording's own. `differences` lists where the run went another way than the recording; when
/// it is empty, the new score is the score of the recorded run under today's checks and rules.
pub fn rescore(task: &EvalTask, rec: &Recording, price: Price) -> Rescored {
    let replies: Vec<String> = rec.of("ask").map(|e| e["reply"]["text"].as_str().unwrap_or("").to_owned()).collect();
    let again = run_task(task, Scripted::new(&replies), price, 0.0);
    let differences = diff(&rec.lines(), &again.recording.lines());
    let checks = task.checks(&again.world, rec);
    let score = Score::of(task.id, rec, price, checks, again.score.violations.clone());
    Rescored { score, differences }
}

/// A recorded run scored again by [`rescore`].
pub struct Rescored {
    pub score: Score,
    pub differences: Vec<String>,
}
