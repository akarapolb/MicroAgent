//! Step 11.4: nobody there. A job runs while the person is away, so every step that needs them is
//! held: the host saves the task, keeps the [`Held`] to show them later, and the run waits. Nothing
//! that sends, buys, deletes or signs runs without their yes, and nothing is answered for them.

use microagent::{Agent, Sends, Step};
use serde_json::{json, Value};

use crate::clock::DAY;
use crate::job::Job;

/// Whether a step needs the person. `Some` with what they would be asked: hold the run. `None`:
/// the host may carry on by itself (ask the model, give facts, run an allowed call, check a call
/// after a restore, or finish).
///
/// Held: an approval, a hand-over, a question, a plan, and a call of the host's own tools that
/// asks. A host that answers any of these by itself is answering for the person.
pub fn nobody_there(step: &Step) -> Option<String> {
    match step {
        Step::Approve(a) => {
            let j = &a.judged.judgement;
            let mut text = format!("{} ({}): {}", j.title, j.place, a.why);
            for f in &j.facts {
                text.push_str(&format!("\n{}: {}", f.name, f.value));
            }
            match &j.sends {
                Sends::Text(t) => text.push_str(&format!("\nIt would send: {t}")),
                Sends::Nothing => {}
                // Not known, or a kind this version does not know.
                _ => text.push_str("\nWhat it would send is not known."),
            }
            Some(text)
        }
        Step::HandOver(h) => Some(format!("Do this yourself: {} ({})", h.judged.judgement.title, h.judged.judgement.place)),
        Step::Question(q) => Some(q.clone()),
        Step::Plan(steps) => Some(format!("Approve the plan:\n{}", steps.iter().map(|s| format!("- {s}")).collect::<Vec<_>>().join("\n"))),
        Step::Run(c) if c.ask => Some(c.summary.clone()),
        // What the host does by itself: talk to the model, run what needs no yes, report facts,
        // and say whether a call happened, from its own records.
        Step::Ask(_) | Step::Summarize(_) | Step::Run(_) | Step::Inspect(_) | Step::Check(_) | Step::Done(_) => None,
        // A step this version does not know may need the person: it is held.
        _ => Some("The agent stopped at a step this version of the jobs does not know: the person decides what happens next.".into()),
    }
}

/// A run held for the person: what to show them, and what to open when they answer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Held {
    pub job: String,
    /// What they are asked, in words.
    pub ask: String,
    pub snapshot: String,
    /// Pass it to `Reopen::latest`.
    pub revision: u64,
    pub since: u64,
    /// After this the ask lapses: the host opens the task and stops it.
    pub until: u64,
}

impl Held {
    /// Holds the run at `step`, if the step needs the person; saves the agent as it is. The ask
    /// lapses after the job's `hold_days`, and never later than its end date.
    pub fn new(job: &Job, agent: &Agent, step: &Step, now: u64) -> Option<Held> {
        let ask = nobody_there(step)?;
        let until = (now + u64::from(job.limits.hold_days) * DAY).min(job.ends);
        Some(Held { job: job.id.clone(), ask, snapshot: agent.snapshot(), revision: agent.revision(), since: now, until })
    }

    /// Whether the person took too long: open the task, call `stop`, and end the run.
    pub fn lapsed(&self, now: u64) -> bool {
        now >= self.until
    }

    pub fn to_json(&self) -> String {
        json!({"job": self.job, "ask": self.ask, "snapshot": self.snapshot, "revision": self.revision, "since": self.since, "until": self.until}).to_string()
    }

    pub fn from_json(text: &str) -> Result<Held, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("a held run is JSON: {e}"))?;
        let s = |k: &str| v[k].as_str().map(str::to_owned).ok_or(format!("a held run has {k}"));
        let n = |k: &str| v[k].as_u64().ok_or(format!("a held run has {k}"));
        Ok(Held { job: s("job")?, ask: s("ask")?, snapshot: s("snapshot")?, revision: n("revision")?, since: n("since")?, until: n("until")? })
    }
}
