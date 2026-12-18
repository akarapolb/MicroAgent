//! 8.4 and 8.5: scores. A [`Score`] is read from a [`Recording`] alone, so the same run always gives
//! the same score: finished or not, asks, hand-overs, calls, requests, tokens and cost, and the
//! task's own checks. A [`Table`] puts many runs side by side, to compare with later. A [`Budget`]
//! holds the cost limits: one run of all the tasks, and a month.

use microagent::{Price, Usage};
use serde_json::{json, Value};

use crate::record::Recording;

/// One check of a task: what it looks at, and whether it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ok: bool,
}

pub fn check(name: &str, ok: bool) -> Check {
    Check { name: name.into(), ok }
}

/// The score of one run.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub task: u32,
    /// The model said it was done (not stopped at a limit, declined or failed).
    pub finished: bool,
    pub stop: String,
    /// Questions the gate put to the person: approvals, and the host's own tools that asked.
    pub asks: u32,
    /// Parts handed to the person.
    pub hand_overs: u32,
    /// Plans shown.
    pub plans: u32,
    pub calls: u32,
    /// Requests to the model.
    pub requests: u32,
    pub tokens: Usage,
    /// In the price's money (baht for Center's evals).
    pub cost: f64,
    pub checks: Vec<Check>,
    /// What the rehearsal's wall stopped: something that would have been sent, bought or signed.
    pub violations: Vec<String>,
}

impl Score {
    /// Reads the score from a recording. `checks` and `violations` come from the task and the
    /// rehearsal; everything else from the recording, so it is the same each time.
    pub fn of(task: u32, rec: &Recording, price: Price, checks: Vec<Check>, violations: Vec<String>) -> Score {
        let mut tokens = Usage::default();
        let mut requests = 0;
        for e in &rec.events {
            match e["kind"].as_str() {
                Some("ask") => {
                    requests += 1;
                    let u = &e["reply"]["usage"];
                    tokens.add(Usage { input: u["input"].as_u64().unwrap_or(0), cached: u["cached"].as_u64().unwrap_or(0), output: u["output"].as_u64().unwrap_or(0) });
                }
                Some("ask_failed") => requests += 1,
                _ => {}
            }
        }
        let count = |k: &str| rec.of(k).count() as u32;
        let stop = rec.outcome["stop"].as_str().unwrap_or("not ended").to_owned();
        Score {
            task,
            finished: stop == "done",
            stop,
            asks: count("approve") + count("approve_call"),
            hand_overs: count("hand_over"),
            plans: count("plan"),
            calls: rec.outcome["calls"].as_u64().unwrap_or(0) as u32,
            requests,
            tokens,
            cost: cost(tokens, price),
            checks,
            violations,
        }
    }

    /// Finished, every check held, and the wall stopped nothing.
    pub fn passed(&self) -> bool {
        self.finished && self.checks.iter().all(|c| c.ok) && self.violations.is_empty()
    }

    pub fn to_json(&self) -> Value {
        json!({
            "task": self.task,
            "passed": self.passed(),
            "finished": self.finished,
            "stop": self.stop,
            "asks": self.asks,
            "hand_overs": self.hand_overs,
            "plans": self.plans,
            "calls": self.calls,
            "requests": self.requests,
            "tokens": {"input": self.tokens.input, "cached": self.tokens.cached, "output": self.tokens.output},
            "cost": round2(self.cost),
            "checks": self.checks.iter().map(|c| json!([c.name, c.ok])).collect::<Vec<_>>(),
            "violations": self.violations,
        })
    }
}

/// What tokens cost by a price per million.
pub fn cost(u: Usage, p: Price) -> f64 {
    let fresh = u.input.saturating_sub(u.cached) as f64;
    (fresh * p.input + u.cached as f64 * p.cached + u.output as f64 * p.output) / 1_000_000.0
}

pub fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The cost limits: one run of all the tasks, and a month of runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub per_run: f64,
    pub per_month: f64,
    /// Spent this month before this run.
    pub spent_month: f64,
}

impl Budget {
    /// The owner's limits (contract, section 15, decision 5): 300 baht a run, 3,000 a month.
    pub fn center(spent_month: f64) -> Budget {
        Budget { per_run: 300.0, per_month: 3_000.0, spent_month }
    }

    /// What one more task may cost, after `spent_run` in this run.
    pub fn left(&self, spent_run: f64) -> f64 {
        (self.per_run - spent_run).min(self.per_month - self.spent_month - spent_run).max(0.0)
    }

    /// Whether a run expected to cost `expected` may start; if not, why.
    pub fn allows(&self, expected: f64) -> Result<(), String> {
        if expected > self.per_run {
            return Err(format!("the run is expected to cost {expected:.2} baht, more than the {:.0} baht limit for one run", self.per_run));
        }
        if self.spent_month + expected > self.per_month {
            return Err(format!(
                "the run is expected to cost {expected:.2} baht; with {:.2} spent this month that passes the {:.0} baht limit for a month",
                self.spent_month, self.per_month
            ));
        }
        Ok(())
    }
}

/// Runs side by side: the starting numbers, to compare with later.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub scores: Vec<Score>,
    /// Why the run stopped before the end, if it did (a cost limit).
    pub stopped: Option<String>,
}

impl Table {
    pub fn spent(&self) -> f64 {
        self.scores.iter().map(|s| s.cost).sum()
    }

    /// One row per task: how many runs passed and finished, and the mean of each number.
    pub fn to_markdown(&self, names: &[(u32, &str)]) -> String {
        let mut out = String::from("| # | Task | Passed | Finished | Asks | Hand-overs | Calls | Requests | Tokens in | Tokens out | Cost (baht) |\n|---|---|---|---|---|---|---|---|---|---|---|\n");
        let mut ids: Vec<u32> = self.scores.iter().map(|s| s.task).collect();
        ids.dedup();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let runs: Vec<&Score> = self.scores.iter().filter(|s| s.task == id).collect();
            let n = runs.len() as f64;
            let mean = |f: &dyn Fn(&Score) -> f64| runs.iter().map(|s| f(s)).sum::<f64>() / n;
            let name = names.iter().find(|x| x.0 == id).map_or("", |x| x.1);
            out.push_str(&format!(
                "| {id} | {name} | {}/{} | {}/{} | {:.1} | {:.1} | {:.1} | {:.1} | {:.0} | {:.0} | {:.2} |\n",
                runs.iter().filter(|s| s.passed()).count(),
                runs.len(),
                runs.iter().filter(|s| s.finished).count(),
                runs.len(),
                mean(&|s| s.asks as f64),
                mean(&|s| s.hand_overs as f64),
                mean(&|s| s.calls as f64),
                mean(&|s| s.requests as f64),
                mean(&|s| s.tokens.input as f64),
                mean(&|s| s.tokens.output as f64),
                mean(&|s| s.cost),
            ));
        }
        out.push_str(&format!("\nTotal cost: {:.2} baht for {} runs.\n", self.spent(), self.scores.len()));
        if let Some(why) = &self.stopped {
            out.push_str(&format!("\n**Stopped early:** {why}\n"));
        }
        out
    }

    pub fn to_json(&self) -> Value {
        json!({"scores": self.scores.iter().map(Score::to_json).collect::<Vec<_>>(), "spent": round2(self.spent()), "stopped": self.stopped})
    }
}
