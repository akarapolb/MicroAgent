//! Step 11.3: the check. Is a job due, is it allowed, is it already running? The [`Book`] keeps
//! what the check needs for every job, and the host stores it as text between runs. Time always
//! comes from the host, so a test moves it by hand.
//!
//! Step 11.6: no loops, a daily limit, and what to do after a missed run. A file written by any
//! job's run never starts a job (so a job that writes to the folder it watches does not wake
//! itself), a job runs at most `per_day` times a local day, and a scheduled time missed while the
//! computer was off is skipped, or run once, as the job says; never caught up one by one.

use std::collections::BTreeMap;

use microagent::{Effect, Step};
use serde_json::{json, Value};

use crate::clock::{local_day, DAY, MINUTE};
use crate::event::Event;
use crate::job::{Job, Late, Start};

/// What the check says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// Start a run. `late`: its time passed while nobody could run it, and the job says to run
    /// once anyway.
    Run { late: bool },
    /// A scheduled run was missed and the job says to skip it: call [`Book::skip`], so the next
    /// time counts from now.
    Skip,
    /// Do nothing now, for this reason.
    Wait(Why),
}

/// Why a job does not run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Why {
    /// Its time has not come, or (for an event job) no event came.
    NotDue,
    /// The event is not one it listens for.
    NotWatched,
    /// A run is under way.
    Running,
    /// A run is waiting for the person to answer.
    Held,
    /// A run has gone on longer than the job allows and nobody is waiting for the person: the host
    /// opens its snapshot to see what became of it, then calls [`Book::end`].
    Stuck,
    /// Its end date has passed.
    Ended,
    /// It has run as often today as it may.
    DailyLimit,
    /// The event came from a job's own write.
    OwnWrite,
}

/// A run under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// Its number, from 1.
    pub run: u32,
    pub since: u64,
    /// When it began waiting for the person, if it is.
    pub held: Option<u64>,
}

/// What the book knows of one job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct State {
    /// When it last started or skipped a scheduled time.
    pub last: Option<u64>,
    /// When its recent runs started: the last two days are kept.
    pub starts: Vec<u64>,
    pub running: Option<Running>,
    /// Runs started so far.
    pub runs: u32,
    /// Scheduled times skipped because they were missed.
    pub skipped: u32,
    /// Paths its runs wrote to, with when, so its own writes do not start it again.
    pub wrote: Vec<(String, u64)>,
}

/// Every job's state, for the check. Store it with [`Book::to_json`] after each change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    states: BTreeMap<String, State>,
}

const KEEP_STARTS: u64 = 2 * DAY;
/// How long a job's writes are remembered, so they do not start a job.
pub const KEEP_WRITES: u64 = 7 * DAY;
/// The most writes remembered for one job.
pub const MAX_WRITES: usize = 1000;

/// A path in the one form used to compare writes and events: forward slashes, ASCII letters in
/// lower case, no slash at the end. Lower case errs on the side of ignoring an event, never of
/// looping; only ASCII is folded, so the form has the same length as the path.
pub fn same_path(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase()
}

impl Book {
    pub fn new() -> Book {
        Book::default()
    }

    /// What it knows of a job (a job it has not seen yet has a fresh state).
    pub fn state(&self, job: &str) -> State {
        self.states.get(job).cloned().unwrap_or_default()
    }

    /// Forgets a job the person removed.
    pub fn remove(&mut self, job: &str) {
        self.states.remove(job);
    }

    /// Whether the job should run now. `event` is the event that just came, if any; a scheduled
    /// job is checked with `None`. Changes nothing: use [`Book::begin`] to start a run.
    pub fn check(&self, job: &Job, now: u64, utc_offset_minutes: i32, event: Option<&Event>) -> Check {
        let st = self.states.get(&job.id);
        if now >= job.ends {
            return Check::Wait(Why::Ended);
        }
        if now < job.made {
            return Check::Wait(Why::NotDue);
        }
        if let Some(r) = st.and_then(|s| s.running.as_ref()) {
            return Check::Wait(if r.held.is_some() {
                Why::Held
            } else if now.saturating_sub(r.since) > u64::from(job.limits.run_minutes) * MINUTE {
                Why::Stuck
            } else {
                Why::Running
            });
        }
        let last = st.and_then(|s| s.last);
        match &job.start {
            Start::Every(t) => {
                if event.is_some() {
                    return Check::Wait(Why::NotWatched);
                }
                // A job that never ran counts from when it was made: a daily 09:00 made at 10:00
                // first runs tomorrow.
                if !t.due(Some(last.unwrap_or(job.made)), now, utc_offset_minutes) {
                    return Check::Wait(Why::NotDue);
                }
            }
            Start::On(w) => match event {
                None => return Check::Wait(Why::NotDue),
                Some(e) if !w.matches(e) => return Check::Wait(Why::NotWatched),
                Some(e) if self.wrote_by_a_job(e, now) => return Check::Wait(Why::OwnWrite),
                Some(_) => {}
            },
        }
        let today = local_day(now, utc_offset_minutes);
        if st.map_or(0, |s| s.starts.iter().filter(|t| local_day(**t, utc_offset_minutes) == today).count()) >= job.limits.per_day as usize {
            return Check::Wait(Why::DailyLimit);
        }
        if let Start::Every(t) = &job.start {
            let since = t.due_since(Some(last.unwrap_or(job.made)), now, utc_offset_minutes).unwrap_or(now);
            if now.saturating_sub(since) > u64::from(job.limits.late_after) * MINUTE {
                return match job.limits.late {
                    Late::Skip => Check::Skip,
                    Late::RunOnce => Check::Run { late: true },
                };
            }
        }
        Check::Run { late: false }
    }

    /// Whether a file event comes from a write by any job's run in the last [`KEEP_WRITES`].
    fn wrote_by_a_job(&self, event: &Event, now: u64) -> bool {
        let Event::FileArrived { host, .. } = event else { return false };
        let host = same_path(host);
        self.states.values().any(|s| s.wrote.iter().any(|(p, t)| *p == host && now.saturating_sub(*t) < KEEP_WRITES))
    }

    /// Shows the book a step of a job's run before the host carries it out, so the paths the run
    /// writes to are known. A call that does more than look and names a path in `host` or
    /// `to_host` (as the files extension does) counts as a write there.
    pub fn note(&mut self, job: &str, step: &Step, now: u64) {
        let Step::Run(c) = step else { return };
        let Some(j) = &c.judged else { return };
        if j.judgement.effects.iter().all(|e| *e == Effect::Look) && !j.judgement.effects.is_empty() {
            return;
        }
        let st = self.states.entry(job.to_owned()).or_default();
        for key in ["host", "to_host"] {
            if let Some(p) = c.args[key].as_str() {
                st.wrote.push((same_path(p), now));
            }
        }
        st.wrote.retain(|(_, t)| now.saturating_sub(*t) < KEEP_WRITES);
        let over = st.wrote.len().saturating_sub(MAX_WRITES);
        st.wrote.drain(..over);
    }

    /// Checks and, if the job should run, starts a run in the same step, so it cannot start twice.
    /// Returns the run's number, or what the check said.
    pub fn begin(&mut self, job: &Job, now: u64, utc_offset_minutes: i32, event: Option<&Event>) -> Result<u32, Check> {
        match self.check(job, now, utc_offset_minutes, event) {
            Check::Run { .. } => {}
            other => return Err(other),
        }
        let st = self.states.entry(job.id.clone()).or_default();
        st.runs += 1;
        st.running = Some(Running { run: st.runs, since: now, held: None });
        if matches!(job.start, Start::Every(_)) {
            st.last = Some(now);
        }
        st.starts.retain(|t| now.saturating_sub(*t) < KEEP_STARTS);
        st.starts.push(now);
        Ok(st.runs)
    }

    /// The run is waiting for the person (step 11.4).
    pub fn hold(&mut self, job: &str, now: u64) {
        if let Some(r) = self.states.get_mut(job).and_then(|s| s.running.as_mut()) {
            r.held = Some(now);
        }
    }

    /// The person answered: the run goes on.
    pub fn answered(&mut self, job: &str) {
        if let Some(r) = self.states.get_mut(job).and_then(|s| s.running.as_mut()) {
            r.held = None;
        }
    }

    /// The run ended, however it ended.
    pub fn end(&mut self, job: &str) {
        if let Some(s) = self.states.get_mut(job) {
            s.running = None;
        }
    }

    /// A missed scheduled time is skipped: the next one counts from now.
    pub fn skip(&mut self, job: &str, now: u64) {
        let st = self.states.entry(job.to_owned()).or_default();
        st.last = Some(now);
        st.skipped += 1;
    }

    pub fn to_json(&self) -> String {
        let mut o = serde_json::Map::new();
        for (id, s) in &self.states {
            o.insert(
                id.clone(),
                json!({
                    "last": s.last, "starts": s.starts, "runs": s.runs, "skipped": s.skipped,
                    "running": s.running.as_ref().map(|r| json!({"run": r.run, "since": r.since, "held": r.held})),
                    "wrote": s.wrote.iter().map(|(p, t)| json!([p, t])).collect::<Vec<_>>(),
                }),
            );
        }
        json!({"jobs": o}).to_string()
    }

    pub fn from_json(text: &str) -> Result<Book, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("the book is JSON: {e}"))?;
        let jobs = v["jobs"].as_object().ok_or("the book lists its jobs")?;
        let mut book = Book::new();
        for (id, s) in jobs {
            let running = match &s["running"] {
                Value::Null => None,
                r => Some(Running { run: r["run"].as_u64().unwrap_or(0) as u32, since: r["since"].as_u64().ok_or("a run has its start")?, held: r["held"].as_u64() }),
            };
            let st = State {
                last: s["last"].as_u64(),
                starts: s["starts"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect(),
                running,
                runs: s["runs"].as_u64().unwrap_or(0) as u32,
                skipped: s["skipped"].as_u64().unwrap_or(0) as u32,
                wrote: s["wrote"].as_array().into_iter().flatten().filter_map(|w| Some((w[0].as_str()?.to_owned(), w[1].as_u64()?))).collect(),
            };
            book.states.insert(id.clone(), st);
        }
        Ok(book)
    }
}
