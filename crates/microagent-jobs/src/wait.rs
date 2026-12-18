//! Step 11.1: a task that waits for a time or an event, always with an end date.
//!
//! The model calls `wait`. The host gets it as a `Run`, makes a [`Waiting`] from the call and the
//! agent's snapshot, stores it, and puts the task away. Whenever the host checks (on a timer, or
//! when an event comes), [`Waiting::wake`] says whether to open the task again and what to tell
//! it. Opened, the task gives a `Check` for the `wait` call; the host answers it with that result.

use microagent::{Context, Effect, Extension, Info, Judgement, Kind, Marks, Proposed, Tool, ToolCall, ToolOutput};
use serde_json::{json, Value};

use crate::clock::{when_text, DAY, HOUR};
use crate::event::{Event, Watch};

/// The extension's name.
pub const NAME: &str = "wait";
/// The tool the model calls.
pub const WAIT: &str = "wait";
/// The longest a task may wait, in days.
pub const MAX_WAIT_DAYS: u64 = 30;
/// How long a wait for an event lasts when the model does not say.
pub const DEFAULT_WAIT_DAYS: u64 = 7;

/// What a task waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Until {
    /// This moment (milliseconds since the Unix epoch).
    Time(u64),
    Event(Watch),
}

/// A wait: what for, since when, and the end date after which it stops waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Wait {
    pub until: Until,
    pub since: u64,
    /// After this, the task wakes and is told nothing came. For a time, the time itself.
    pub ends: u64,
}

/// What a wait came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Woke {
    /// Not yet: keep it put away.
    NotYet,
    Time,
    Event(Event),
    /// The end date passed and nothing came.
    Ended,
}

impl Wait {
    /// Waits until `at`. Refused if `at` is not after `now` or more than [`MAX_WAIT_DAYS`] away.
    pub fn time(at: u64, now: u64) -> Result<Wait, String> {
        if at <= now {
            return Err("the time to wait for has passed".into());
        }
        if at - now > MAX_WAIT_DAYS * DAY {
            return Err(format!("a task waits at most {MAX_WAIT_DAYS} days"));
        }
        Ok(Wait { until: Until::Time(at), since: now, ends: at })
    }

    /// Waits for an event until `ends`. Every wait has an end date, at most [`MAX_WAIT_DAYS`] away.
    pub fn event(watch: Watch, now: u64, ends: u64) -> Result<Wait, String> {
        if ends <= now {
            return Err("the end date has passed".into());
        }
        if ends - now > MAX_WAIT_DAYS * DAY {
            return Err(format!("a task waits at most {MAX_WAIT_DAYS} days"));
        }
        Ok(Wait { until: Until::Event(watch), since: now, ends })
    }

    /// The wait the model asked for in a `wait` call, starting at `now`.
    pub fn from_call(call: &ToolCall, now: u64) -> Result<Wait, String> {
        let a = &call.args;
        if let Some(h) = a["hours"].as_f64() {
            return Wait::time(now + (h * HOUR as f64).round().max(1.0) as u64, now);
        }
        let folder = a["folder"].as_str().ok_or("wait names hours or a folder")?;
        let days = a["days"].as_f64().unwrap_or(DEFAULT_WAIT_DAYS as f64);
        Wait::event(Watch::file(folder, a["match"].as_str().unwrap_or("*")), now, now + (days * DAY as f64).round() as u64)
    }

    /// Whether it is over at `now`, given an event that just came (if any).
    pub fn check(&self, now: u64, event: Option<&Event>) -> Woke {
        match &self.until {
            Until::Time(at) if now >= *at => Woke::Time,
            Until::Event(w) => match event {
                Some(e) if now < self.ends && w.matches(e) => Woke::Event(e.clone()),
                _ if now >= self.ends => Woke::Ended,
                _ => Woke::NotYet,
            },
            _ => Woke::NotYet,
        }
    }

    pub fn describe(&self, utc_offset_minutes: i32) -> String {
        match &self.until {
            Until::Time(at) => format!("until {}", when_text(*at, utc_offset_minutes)),
            Until::Event(w) => format!("until {}, at most until {}", w.describe(), when_text(self.ends, utc_offset_minutes)),
        }
    }

    pub fn to_json(&self) -> Value {
        let until = match &self.until {
            Until::Time(at) => json!({"time": at}),
            Until::Event(w) => json!({"event": w.to_json()}),
        };
        json!({"until": until, "since": self.since, "ends": self.ends})
    }

    pub fn from_json(v: &Value) -> Result<Wait, String> {
        let since = v["since"].as_u64().ok_or("a wait has since")?;
        let ends = v["ends"].as_u64().ok_or("a wait has an end date")?;
        let until = match (v["until"]["time"].as_u64(), v["until"].get("event")) {
            (Some(at), _) => Until::Time(at),
            (None, Some(w)) => Until::Event(Watch::from_json(w)?),
            _ => return Err("a wait is for a time or an event".into()),
        };
        Ok(Wait { until, since, ends })
    }
}

/// A task put away while it waits: the wait, the snapshot, its revision (pass it to
/// `Reopen::latest`), and the number of the `wait` call it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Waiting {
    pub wait: Wait,
    pub snapshot: String,
    pub revision: u64,
    /// `ToolCall::call` of the `wait` call: the `Check` that comes after opening has the same.
    pub call: u32,
}

impl Waiting {
    /// Put away right after the agent handed over the `wait` call (`Step::Run`).
    pub fn new(wait: Wait, call: &ToolCall, snapshot: String, revision: u64) -> Waiting {
        Waiting { wait, snapshot, revision, call: call.call }
    }

    /// `Some` with the result to give the `wait` call once the task should wake, `None` to keep
    /// waiting. The text of an event is marked as outside and private.
    pub fn wake(&self, now: u64, event: Option<&Event>, utc_offset_minutes: i32) -> Option<ToolOutput> {
        let at = when_text(now, utc_offset_minutes);
        match self.wait.check(now, event) {
            Woke::NotYet => None,
            Woke::Time => Some(ToolOutput::ok(format!("The wait is over: it is now {at}.")).marked(Marks::none())),
            Woke::Event(e) => Some(ToolOutput::ok(format!("The wait is over at {at}. What came, written by others:\n{}", e.text())).marked(e.marks())),
            Woke::Ended => Some(ToolOutput::ok(format!("The wait reached its end date ({at}) and nothing came.")).marked(Marks::none())),
        }
    }

    pub fn to_json(&self) -> String {
        json!({"wait": self.wait.to_json(), "snapshot": self.snapshot, "revision": self.revision, "call": self.call}).to_string()
    }

    pub fn from_json(text: &str) -> Result<Waiting, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("a waiting task is JSON: {e}"))?;
        Ok(Waiting {
            wait: Wait::from_json(&v["wait"])?,
            snapshot: v["snapshot"].as_str().ok_or("a waiting task holds its snapshot")?.to_owned(),
            revision: v["revision"].as_u64().unwrap_or(0),
            call: v["call"].as_u64().unwrap_or(0) as u32,
        })
    }
}

/// The extension that gives the model `wait`. Waiting only looks: it changes nothing.
#[derive(Default)]
pub struct Waits;

impl Waits {
    pub fn new() -> Waits {
        Waits
    }
}

fn check_args(a: &Value) -> Result<Value, String> {
    let hours = a.get("hours").filter(|v| !v.is_null());
    let folder = a.get("folder").filter(|v| !v.is_null());
    match (hours, folder) {
        (Some(_), Some(_)) => return Err("wait for hours or for a folder, not both".into()),
        (None, None) => return Err("say how many hours to wait, or which folder to wait on".into()),
        _ => {}
    }
    if let Some(h) = hours.and_then(Value::as_f64) {
        if !(h > 0.0 && h <= (MAX_WAIT_DAYS * 24) as f64) {
            return Err(format!("hours is more than 0 and at most {}", MAX_WAIT_DAYS * 24));
        }
    }
    if let Some(d) = a.get("days").and_then(Value::as_f64) {
        if !(d > 0.0 && d <= MAX_WAIT_DAYS as f64) {
            return Err(format!("days is more than 0 and at most {MAX_WAIT_DAYS}"));
        }
    }
    Ok(a.clone())
}

impl Extension for Waits {
    fn info(&self) -> Info {
        Info::new(NAME, env!("CARGO_PKG_VERSION"))
    }

    fn tools(&self) -> Vec<Tool> {
        vec![Tool::new(
            WAIT,
            &format!("Puts the task away until a time comes or a file arrives, then carries on. Give hours, or a folder (and a name to match, like *.pdf). A wait for a file ends after days (at most {MAX_WAIT_DAYS}, {DEFAULT_WAIT_DAYS} if not given) even if nothing came."),
        )
        .opt("hours", Kind::Number, "How many hours to wait")
        .opt("folder", Kind::Text, "The picked folder to wait on, for a file to arrive")
        .opt("match", Kind::Text, "The file name to wait for, with * and ?")
        .opt("days", Kind::Number, "For a file: the most days to wait")
        .validate(check_args)]
    }

    fn judge(&self, call: &Proposed, _facts: &Value, _ctx: &Context) -> Judgement {
        let a = &call.args;
        let title = match (a["hours"].as_f64(), a["folder"].as_str()) {
            (Some(h), _) => format!("Wait {h} hours"),
            (None, Some(f)) => format!("Wait for {}", Watch::file(f, a["match"].as_str().unwrap_or("*")).describe()),
            _ => return Judgement::unclear(),
        };
        Judgement::new(&title, "wait", &[Effect::Look])
    }
}
