//! 8.2: replaying a recording without a model. [`Player`] is a host that answers the agent from a
//! [`Recording`]: the model's replies in order, and the facts, results and the person's answers for
//! the same call. Run with the same agent, it gives the same lines; run with a changed rule, the
//! lines that changed are the differences ([`replay`]).

use microagent::{run, Agent, Answer, Approval, Ended, HandOver, Host, Inspect, ModelRequest, Outcome, Reply, ToolCall, ToolOutput};
use serde_json::{json, Value};

use crate::record::{output_from, reply_from, Recorder, Recording};
use crate::redact::Redactor;

/// A host that plays a recording back.
pub struct Player<'a> {
    rec: &'a Recording,
    used: Vec<bool>,
    /// What the agent asked for that the recording does not have, in order.
    pub misses: Vec<String>,
}

impl<'a> Player<'a> {
    pub fn new(rec: &'a Recording) -> Player<'a> {
        Player { rec, used: vec![false; rec.events.len()], misses: Vec::new() }
    }

    /// The first event not used yet of one of these kinds that fits.
    fn take(&mut self, kinds: &[&str], fits: impl Fn(&Value) -> bool) -> Option<&'a Value> {
        let rec = self.rec;
        let i = rec.events.iter().enumerate().position(|(i, e)| !self.used[i] && kinds.iter().any(|k| e["kind"] == *k) && fits(e))?;
        self.used[i] = true;
        Some(&rec.events[i])
    }

    fn same_call(tool: &str, args: &Value) -> impl Fn(&Value) -> bool {
        let (tool, args) = (tool.to_owned(), args.clone());
        move |e: &Value| e["tool"] == tool.as_str() && e["args"] == args
    }

    fn same_place(title: &str, place: &str) -> impl Fn(&Value) -> bool {
        let (title, place) = (title.to_owned(), place.to_owned());
        move |e: &Value| e["title"] == title.as_str() && e["place"] == place.as_str()
    }
}

impl Host for Player<'_> {
    fn ask_model(&mut self, request: &ModelRequest) -> Result<String, String> {
        self.ask(request).map(|r| r.text)
    }

    fn ask(&mut self, _: &ModelRequest) -> Result<Reply, String> {
        match self.take(&["ask", "ask_failed"], |_| true) {
            Some(e) if e["kind"] == "ask" => Ok(reply_from(&e["reply"])),
            Some(e) => Err(e["why"].as_str().unwrap_or("failed").to_owned()),
            None => {
                self.misses.push("a reply from the model".into());
                Err("the recording has no more replies".into())
            }
        }
    }

    fn summarize(&mut self, _: &ModelRequest) -> Result<String, String> {
        match self.take(&["summarize"], |_| true) {
            Some(e) if e["ok"] == json!(true) => Ok(e["text"].as_str().unwrap_or("").to_owned()),
            Some(_) => Err("failed".into()),
            None => {
                self.misses.push("a summary".into());
                Err("the recording has no summary here".into())
            }
        }
    }

    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
        match self.take(&["run"], Self::same_call(&call.name, &call.args)) {
            Some(e) => output_from(&e["output"]),
            None => {
                self.misses.push(format!("the result of {} {}", call.name, call.args));
                ToolOutput::error("this call is not in the recording")
            }
        }
    }

    fn approve_plan(&mut self, _: &[String]) -> bool {
        self.take(&["plan"], |_| true).is_none_or(|e| e["yes"] == json!(true))
    }

    fn approve_call(&mut self, call: &ToolCall) -> bool {
        match self.take(&["approve_call"], Self::same_call(&call.name, &call.args)) {
            Some(e) => e["yes"] == json!(true),
            None => {
                self.misses.push(format!("the answer for {}", call.name));
                false
            }
        }
    }

    fn inspect(&mut self, step: &Inspect) -> Result<Value, String> {
        match self.take(&["inspect"], Self::same_call(&step.tool, &step.args)) {
            Some(e) if e.get("facts").is_some() => Ok(e["facts"].clone()),
            Some(e) => Err(e["error"].as_str().unwrap_or("could not look").to_owned()),
            None => {
                self.misses.push(format!("the facts for {} {}", step.tool, step.args));
                Err("these facts are not in the recording".into())
            }
        }
    }

    fn approve(&mut self, a: &Approval) -> Answer {
        let j = &a.judged.judgement;
        match self.take(&["approve"], Self::same_place(&j.title, &j.place)) {
            Some(e) => Answer::from_name(e["answer"].as_str().unwrap_or("")).filter(|ans| *ans == Answer::No || a.offers.contains(ans)).unwrap_or(Answer::No),
            None => {
                self.misses.push(format!("the answer to \"{}\"", j.title));
                Answer::No
            }
        }
    }

    fn hand_over(&mut self, h: &HandOver) -> Ended {
        let j = &h.judged.judgement;
        match self.take(&["hand_over"], Self::same_place(&j.title, &j.place)) {
            Some(e) => Ended::from_name(e["ended"].as_str().unwrap_or("")).unwrap_or(Ended::NotDone),
            None => Ended::NotDone,
        }
    }

    fn still_same(&mut self, call: &ToolCall) -> bool {
        self.take(&["still_same"], Self::same_call(&call.name, &call.args)).is_none_or(|e| e["same"] == json!(true))
    }

    fn check(&mut self, call: &ToolCall) -> Ended {
        self.take(&["check"], Self::same_call(&call.name, &call.args)).and_then(|e| Ended::from_name(e["ended"].as_str().unwrap_or(""))).unwrap_or(Ended::Unknown)
    }

    fn ask_person(&mut self, _: &str) -> Option<String> {
        self.take(&["question"], |_| true).and_then(|e| e["answer"].as_str().map(str::to_owned))
    }
}

/// A recording played again.
#[derive(Clone, Debug)]
pub struct Replayed {
    /// The new run, recorded.
    pub recording: Recording,
    pub outcome: Outcome,
    /// The lines that changed: `- ` for one only the old run has, `+ ` for one only the new run
    /// has. Empty when the agent did the same.
    pub differences: Vec<String>,
    /// What the agent asked for that the recording does not have.
    pub misses: Vec<String>,
}

impl Replayed {
    pub fn same(&self) -> bool {
        self.differences.is_empty()
    }
}

/// Plays `rec` to `agent`, made as for the recorded run or with a rule changed, and compares what
/// it does. No model is called.
pub fn replay(rec: &Recording, agent: &mut Agent) -> Replayed {
    let mut host = Recorder::new(Player::new(rec), &rec.task, &rec.context, Redactor::new());
    let outcome = run(agent, &mut host, &rec.task, &rec.context);
    let (recording, player) = host.finish(&outcome, agent.spans());
    let differences = diff(&rec.lines(), &recording.lines());
    Replayed { recording, outcome, differences, misses: player.misses }
}

/// The lines only one side has, in order, by the longest run they share.
pub fn diff(old: &[String], new: &[String]) -> Vec<String> {
    let (n, m) = (old.len(), new.len());
    let mut l = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if old[i] == new[j] { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && old[i] == new[j] {
            i += 1;
            j += 1;
        } else if i < n && (j == m || l[i + 1][j] >= l[i][j + 1]) {
            out.push(format!("- {}", old[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", new[j]));
            j += 1;
        }
    }
    out
}
