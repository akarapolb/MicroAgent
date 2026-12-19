//! Several agents side by side (build part 13). The lead hands work to specialists, and they work
//! at the same time: [`Agent::ready`] lists every step that is ready, and the host carries them
//! out together. A host that knows nothing of this still works: every method returns one ready
//! step, and its answer goes to the agent that step belongs to.
//!
//! The things the agents share (extensions, permissions, kept yeses, marks, known addresses, the
//! step counter) stay with the lead, and are lent to an agent only while it takes an answer, so
//! every call passes the same gate as the lead's own.

use super::*;
use crate::types::{AgentError, AgentId};

/// How agents may work side by side: given to the lead with [`Agent::with_team`]. Off unless the
/// host gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Team {
    /// How many agents may work at once, besides the lead. Further delegations in the same list
    /// wait for one of them to finish.
    pub at_once: usize,
    /// The model may make helpers: agents for a piece of the work, with some of the lead's own
    /// tools and never more. Off by default.
    pub helpers: bool,
    /// The most agents one task may start beside the lead, specialists and helpers together. A
    /// further one is refused. 8 by default. Every agent's requests count against the task's own
    /// limits ([`Config::token_limit`], [`Config::cost_limit`]): at a limit, no agent asks the model
    /// again.
    pub most: u32,
}

impl Team {
    /// `at_once` agents at a time (at least one).
    pub fn new(at_once: usize) -> Team {
        Team { at_once: at_once.max(1), helpers: false, most: 8 }
    }

    /// At most `n` agents in one task (at least one).
    pub fn most(mut self, n: u32) -> Team {
        self.most = n.max(1);
        self
    }

    /// Lets the model make helpers (the `helper` tool).
    pub fn helpers(mut self) -> Team {
        self.helpers = true;
        self
    }
}

/// The longest result a helper gives back: its long reading stays out of the lead's history.
const MAX_HELPER_RESULT: usize = 1500;

/// Tools a helper never has: it cannot hand work on, nor keep notes for the person's later tasks,
/// nor load the lead's skills.
const NOT_FOR_HELPERS: [&str; 5] = [DELEGATE, HELPER, REMEMBER, USE_SKILL, crate::tool_search::FIND_TOOL];

/// A step that is ready, and the agent it belongs to.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Ready {
    pub agent: AgentId,
    /// The agent's name: `lead`, or the specialist's.
    pub name: String,
    pub step: Step,
}

/// An agent at work beside the lead.
pub(super) struct Member {
    pub(super) agent: Box<Agent>,
    pub(super) name: String,
    /// The lead's call it answers.
    pub(super) call: ToolCall,
    /// Its place among the results of the lead's list of calls; `None` for a delegation alone.
    pub(super) slot: Option<usize>,
}

/// The lead's side-by-side work: the host's settings and the agents at work.
#[derive(Default)]
pub(super) struct Crowd {
    pub(super) team: Option<Team>,
    pub(super) members: Vec<Member>,
    /// The agent whose step was returned last: an answer without a number goes to it.
    pub(super) current: AgentId,
    /// The places being changed, and by whom: while agents work side by side, only one at a time
    /// may change a place. Lent with the other shared things.
    pub(super) claims: Vec<Claim>,
    /// This agent works beside others, under this name.
    pub(super) side: Option<String>,
    /// The agent whose ask the person is being shown: asks come one at a time.
    pub(super) asking: Option<AgentId>,
    /// After a stop: the calls beyond the first ([`Outcome::unsettled`]) that may have happened.
    pub(super) unsettled: Vec<ToolCall>,
    /// How many agents this task has started beside the lead.
    pub(super) started: u32,
}

/// A place an agent has begun to change: no other may change it until that agent is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Claim {
    pub(super) place: String,
    pub(super) agent: AgentId,
    pub(super) name: String,
}

impl Crowd {
    pub(super) fn on(&self) -> bool {
        self.team.is_some()
    }

    /// A call that starts an agent beside the lead.
    pub(super) fn hands_over(&self, name: &str) -> bool {
        self.on() && (name == DELEGATE || (name == HELPER && self.team.as_ref().is_some_and(|t| t.helpers)))
    }

    /// As many agents are at work as may be.
    pub(super) fn full(&self) -> bool {
        self.team.as_ref().is_some_and(|t| self.members.len() >= t.at_once)
    }

    /// Whether claims count here: in a member, or in a lead with agents at work beside it.
    fn claiming(&self) -> bool {
        self.side.is_some() || !self.members.is_empty()
    }

    /// Why this agent may not do this now: another is changing the same place. Looking is always
    /// allowed.
    pub(super) fn taken(&self, me: AgentId, j: &Judgement) -> Option<String> {
        if !self.claiming() || j.place.is_empty() || j.only_looks() {
            return None;
        }
        let c = self.claims.iter().find(|c| c.place == j.place && c.agent != me)?;
        Some(format!(
            "Not done: {} is changing {} now, and only one agent at a time may change a place. You may still look at it. Do another part of the work, or finish and say what is left.",
            if c.agent == AgentId(0) { "the lead".to_owned() } else { format!("the agent {}", c.name) },
            c.place
        ))
    }

    /// This agent begins to change the place: it is its own until the agent is done.
    pub(super) fn claim(&mut self, me: AgentId, j: &Judgement) {
        if !self.claiming() || j.place.is_empty() || j.only_looks() || self.claims.iter().any(|c| c.place == j.place) {
            return;
        }
        let name = self.side.clone().unwrap_or_else(|| "lead".into());
        self.claims.push(Claim { place: j.place.clone(), agent: me, name });
    }

    /// The agent at work whose step was returned last, if it is not the lead.
    pub(super) fn member_now(&self) -> Option<usize> {
        self.members.iter().position(|m| m.agent.id == self.current)
    }

    /// The agent at work whose open step has this number.
    pub(super) fn member_with(&self, id: u32) -> Option<usize> {
        self.members.iter().position(|m| m.agent.step_id() == Some(id) || m.agent.unsettled.as_ref().is_some_and(|c| c.id == id))
    }
}

impl Agent {
    /// Lets agents work side by side: the specialists of one list of calls (see
    /// [`Config::max_batch`]) start together, up to `team.at_once`, and [`Agent::ready`] lists
    /// every step that is ready. Without it, specialists work one at a time, as before.
    pub fn with_team(mut self, team: Team) -> Agent {
        self.tools.retain(|t| t.name != HELPER);
        if team.helpers {
            self.tools.push(
                Tool::new(HELPER, "Make a helper for a piece of the work that can be done apart, such as one for each of several suppliers. It does the piece with the tools you give it, which must be your own, and reports back briefly. Several helpers in one list of calls work at the same time.")
                    .arg("task", Kind::Text, "What to do, in full: the helper sees only this and the context")
                    .arg("tools", Kind::List, "The names of the tools it needs, from your own")
                    .opt("name", Kind::Text, "A short name for it, shown to the person")
                    .opt("context", Kind::Text, "Anything it needs to know")
                    .risk(Risk::Read),
            );
        }
        self.crowd.team = Some(team);
        self
    }

    /// The host's settings for agents side by side, if it gave them.
    pub fn team(&self) -> Option<&Team> {
        self.crowd.team.as_ref()
    }

    /// The agents at work beside the lead: number and name.
    pub fn at_work(&self) -> Vec<(AgentId, &str)> {
        self.crowd.members.iter().map(|m| (m.agent.id, m.name.as_str())).collect()
    }

    /// Every step that is ready now, each with its agent: the lead's own, unless it is waiting for
    /// the others, and one for each agent at work. Carry them out at the same time, each once.
    /// Answer a step that has a number ([`Step::Run`], [`Step::Approve`], ...) with the usual
    /// method; it finds its agent by the number. For a step without one ([`Step::Ask`],
    /// [`Step::Question`], [`Step::Summarize`]), call [`Agent::focus`] with its agent first. A step
    /// stays in the list until it is answered.
    pub fn ready(&mut self) -> Vec<Ready> {
        if let Some(c) = self.child.as_mut() {
            // A specialist one at a time, as before.
            let step = c.resume();
            return vec![Ready { agent: c.id, name: self.child_name.clone(), step }];
        }
        let mut all = Vec::new();
        if self.crowd.members.is_empty() || !matches!(self.phase, Phase::Waiting) {
            let step = self.own_step();
            all.push(Ready { agent: self.id, name: "lead".into(), step });
        }
        let mut members = std::mem::take(&mut self.crowd.members);
        for m in &mut members {
            self.lend(&mut m.agent);
            let step = match m.agent.resume() {
                // The step itself does not say whose question it is.
                Step::Question(q) => Step::Question(format!("{} asks: {q}", m.name)),
                other => other,
            };
            self.take_back(&mut m.agent);
            all.push(Ready { agent: m.agent.id, name: m.name.clone(), step });
        }
        self.crowd.members = members;
        if all.len() > 1 {
            // The person is asked one thing at a time: the ask already shown, until it is answered;
            // then the next, in order.
            let shown = self.crowd.asking.filter(|a| all.iter().any(|r| r.agent == *a && asks_person(&r.step)));
            let shown = shown.or_else(|| all.iter().find(|r| asks_person(&r.step)).map(|r| r.agent));
            self.crowd.asking = shown;
            all.retain(|r| !asks_person(&r.step) || Some(r.agent) == shown);
        }
        all
    }

    /// The name of an agent of this task: `lead`, or the specialist's while it is at work.
    pub fn agent_name(&self, agent: AgentId) -> Option<&str> {
        if agent == self.id {
            return Some("lead");
        }
        if self.child.as_ref().is_some_and(|c| c.id == agent) {
            return Some(self.child_name.as_str());
        }
        self.crowd.members.iter().find(|m| m.agent.id == agent).map(|m| m.name.as_str())
    }

    /// For an answer to the person's ask: the agent at work it is for, or an error if that ask is
    /// not the one being shown.
    pub(super) fn crowd_asking(&self, id: u32) -> Result<Option<usize>, AgentError> {
        let shown = |agent: AgentId| self.crowd.members.is_empty() || self.crowd.asking.is_none_or(|a| a == agent);
        let Some(i) = self.crowd.member_with(id) else {
            // The lead's own ask waits its turn too.
            return if shown(self.id) { Ok(None) } else { Err(AgentError::WrongStep) };
        };
        if !shown(self.crowd.members[i].agent.id) {
            return Err(AgentError::WrongStep);
        }
        Ok(Some(i))
    }

    /// Makes this agent's step the current one, so the next answer without a number (a reply, an
    /// answer to a question) goes to it. Returns its step. An error if it has no ready step.
    pub fn focus(&mut self, agent: AgentId) -> Result<Step, AgentError> {
        let r = self.ready().into_iter().find(|r| r.agent == agent).ok_or(AgentError::WrongStep)?;
        self.crowd.current = agent;
        Ok(r.step)
    }

    /// The number of the step this agent waits on, if it has one.
    pub(super) fn step_id(&self) -> Option<u32> {
        match &self.phase {
            Phase::Tool(c) | Phase::Check(c) => Some(c.id),
            Phase::Inspect(s) => Some(s.id),
            Phase::Approve(a) => Some(a.id),
            Phase::HandOver(h) => Some(h.id),
            _ => None,
        }
    }

    /// One ready step: the current agent's if it has one, else the first.
    pub(super) fn next_ready(&mut self) -> Step {
        let list = self.ready();
        let at = list.iter().position(|r| r.agent == self.crowd.current).unwrap_or(0);
        match list.into_iter().nth(at) {
            Some(r) => {
                self.crowd.current = r.agent;
                r.step
            }
            None => self.own_step(),
        }
    }

    /// An answer that cannot be refused, for the agent at work at `i`.
    pub(super) fn pass(&mut self, i: usize, f: impl FnOnce(&mut Agent) -> Step) -> Step {
        match self.deliver(i, |a| Ok(f(a))) {
            Ok(step) => step,
            Err(_) => self.resume(),
        }
    }

    /// Gives an answer to the agent at work at `i`, with the shared things lent to it. Returns a
    /// ready step: its next one, if it can be shown now. A refused answer changes nothing.
    pub(super) fn deliver(&mut self, i: usize, f: impl FnOnce(&mut Agent) -> Result<Step, AgentError>) -> Result<Step, AgentError> {
        let mut m = self.crowd.members.remove(i);
        self.lend(&mut m.agent);
        let r = f(&mut m.agent);
        self.take_back(&mut m.agent);
        self.gather(&mut m);
        let step = match r {
            Ok(s) => s,
            Err(e) => {
                self.crowd.members.insert(i, m);
                return Err(e);
            }
        };
        self.revision += 1;
        self.crowd.current = m.agent.id;
        // The task's limits hold for every agent: at one, none asks the model again.
        let step = match (step, self.over()) {
            (Step::Ask(_) | Step::Summarize(_), Some(stop)) => {
                let st = m.agent.finish(stop, String::new());
                self.gather(&mut m);
                st
            }
            (step, _) => step,
        };
        if let Step::Done(o) = step {
            return Ok(self.member_done(m, o));
        }
        self.crowd.members.insert(i, m);
        Ok(self.next_ready())
    }

    /// The agent's trace and spans become the task's as they happen, each line with its name.
    fn gather(&mut self, m: &mut Member) {
        for e in m.agent.trace.drain(..) {
            self.trace.push(Event { kind: e.kind, text: format!("[{}] {}", m.name, e.text) });
        }
        self.spans.append(&mut m.agent.spans);
    }

    /// The lead's call that hands work over: it counts once, like any call.
    fn handing(&mut self, name: String, args: Value) -> ToolCall {
        let id = self.take_id();
        self.calls += 1;
        let mut call = ToolCall::new(&name, args);
        call.id = id;
        call.call = id;
        call.agent = self.id;
        call.summary = self.summary_for(&name, &call.args);
        self.trace.push(Event { kind: "call", text: format!("{} {}", call.name, call.args) });
        call
    }

    /// A delegation alone: the lead waits for it.
    pub(super) fn start_alone(&mut self, name: String, args: Value) -> Step {
        let call = self.handing(name, args);
        match self.start_member(call.clone(), None) {
            None => {
                self.phase = Phase::Waiting;
                self.next_ready()
            }
            Some(text) => self.conclude(call, text, Vec::new()),
        }
    }

    /// A delegation in a list of calls: it starts now, and its result keeps its place in the list.
    pub(super) fn start_in_batch(&mut self, name: String, args: Value) {
        let call = self.handing(name, args);
        let slot = self.batch_done.len();
        self.batch_done.push((call.clone(), String::new(), Vec::new()));
        if let Some(text) = self.start_member(call, Some(slot)) {
            self.batch_done[slot].1 = text;
        }
    }

    /// Starts an agent for this call. `None` when it is at work; otherwise the text the lead's model
    /// is told, as when it could not start, or ended at once.
    fn start_member(&mut self, call: ToolCall, slot: Option<usize>) -> Option<String> {
        let most = self.crowd.team.as_ref().map_or(u32::MAX, |t| t.most);
        if self.crowd.started >= most {
            let text = format!("Not done: this task may start at most {most} agents, and it has. Do the rest yourself, or finish and say what is left.");
            self.trace.push(Event { kind: "refused", text: text.clone() });
            return Some(text);
        }
        let made = if call.name == HELPER { self.make_helper(&call).map_err(|why| ("refused", format!("Not done: {why}"))) } else { self.make_child(&call).map_err(|why| ("result", format!("Error: {why}"))) };
        let mut child = match made {
            Ok(c) => c,
            Err((kind, text)) => {
                self.trace.push(Event { kind, text: text.clone() });
                return Some(text);
            }
        };
        let name = member_name(&call, self.next_agent);
        self.crowd.started += 1;
        child.id = AgentId(self.next_agent);
        child.crowd.side = Some(name.clone());
        self.next_agent += 1;
        let kind = if call.name == HELPER { "helper" } else { "specialist" };
        self.trace.push(Event { kind, text: format!("{name} is agent {}", child.id.0) });
        self.lend(&mut child);
        let step = child.start(call.args["task"].as_str().unwrap_or(""), call.args["context"].as_str().unwrap_or(""));
        self.take_back(&mut child);
        let mut m = Member { agent: Box::new(child), name, call, slot };
        self.gather(&mut m);
        if let Step::Done(o) = step {
            self.release(m.agent.id);
            let text = member_text(&m.call, &o);
            self.trace.push(Event { kind: "result", text: format!("[{}] {text}", m.name) });
            return Some(text);
        }
        self.crowd.members.push(m);
        None
    }

    /// An agent at work has finished: its result goes to the lead.
    fn member_done(&mut self, m: Member, o: Outcome) -> Step {
        self.release(m.agent.id);
        let text = member_text(&m.call, &o);
        self.trace.push(Event { kind: "result", text: format!("[{}] {text}", m.name) });
        match m.slot {
            None => self.conclude(m.call, text, Vec::new()),
            Some(at) => {
                if let Some(done) = self.batch_done.get_mut(at) {
                    done.1 = text;
                }
                self.after_members()
            }
        }
    }

    /// The places an agent claimed are free again once it is done; the lead's, once none is at work.
    fn release(&mut self, agent: AgentId) {
        self.crowd.claims.retain(|c| c.agent != agent);
        if self.crowd.members.is_empty() {
            self.crowd.claims.clear();
        }
    }

    /// The lead goes on, if it was waiting: more of its list, or the model once all are done.
    pub(super) fn after_members(&mut self) -> Step {
        if !matches!(self.phase, Phase::Waiting) {
            return self.next_ready();
        }
        if self.in_batch() {
            return self.next_in_batch();
        }
        if self.crowd.members.is_empty() {
            // Nothing left to wait for.
            return self.ask();
        }
        self.next_ready()
    }
}

impl Agent {
    /// Every call that may have happened when the task was stopped: the one in
    /// [`Outcome::unsettled`] and, with agents side by side, the others. Settle each with
    /// [`Agent::settle`].
    pub fn unsettled(&self) -> Vec<ToolCall> {
        self.unsettled.iter().chain(&self.crowd.unsettled).cloned().collect()
    }

    /// Stop with agents at work: none starts anything more. Each ends, and every call that was
    /// under way is listed as one that may have happened.
    pub(super) fn stop_all(&mut self) -> Step {
        let mut under = Vec::new();
        for mut m in std::mem::take(&mut self.crowd.members) {
            self.lend(&mut m.agent);
            let step = m.agent.stop();
            self.take_back(&mut m.agent);
            self.gather(&mut m);
            if let Step::Done(o) = step {
                under.extend(o.unsettled);
            }
        }
        self.crowd.claims.clear();
        self.crowd.asking = None;
        self.crowd.current = self.id;
        // The lead's own call, if one was under way, comes first.
        let Step::Done(mut o) = self.stop() else {
            return self.resume();
        };
        for c in under {
            if o.unsettled.is_none() {
                o.unsettled = Some(c.clone());
                self.unsettled = Some(c);
            } else {
                self.crowd.unsettled.push(c);
            }
        }
        if !self.crowd.unsettled.is_empty() {
            self.trace.push(Event { kind: "unsettled", text: format!("{} calls may have happened", self.crowd.unsettled.len() + 1) });
        }
        self.phase = Phase::Done(o.clone());
        Step::Done(o)
    }

    /// The agents at work, in the lead's snapshot: each whole, without the shared things.
    pub(super) fn save_team(&self, v: &mut Value, pictures: bool) {
        if !self.crowd.members.is_empty() {
            if let Some(needs) = v["needs"].as_array_mut() {
                needs.push(json!("team"));
            }
            let exts = self.all_exts();
            v["team"] = json!(self
                .crowd
                .members
                .iter()
                .map(|m| {
                    let mut agent = m.agent.snapshot_value(pictures, Some(exts));
                    agent["team_member"] = json!(true);
                    json!({"id": m.agent.id.0, "name": m.name, "call": call_json(&m.call), "slot": m.slot, "agent": agent})
                })
                .collect::<Vec<_>>());
            v["current"] = json!(self.crowd.current.0);
            v["asking"] = json!(self.crowd.asking.map(|a| a.0));
        }
        if self.crowd.started > 0 {
            v["started"] = json!(self.crowd.started);
        }
        if !self.crowd.claims.is_empty() {
            v["claims"] = json!(self.crowd.claims.iter().map(|c| json!([c.place, c.agent.0, c.name])).collect::<Vec<_>>());
        }
        if !self.crowd.unsettled.is_empty() {
            v["unsettled_more"] = json!(self.crowd.unsettled.iter().map(call_json).collect::<Vec<_>>());
        }
    }

    /// Brings back the agents that were at work, each with the shared things lent while it is
    /// filled in. A call one had handed over comes back as [`Step::Check`].
    pub(super) fn open_team(&mut self, v: &Value, team: Option<Team>, sealed: bool) -> Result<(), AgentError> {
        if team.is_some() {
            self.crowd.team = team;
        }
        let list = v["team"].as_array().cloned().unwrap_or_default();
        if !list.is_empty() && self.crowd.team.is_none() {
            return Err(AgentError::BadSnapshot("agents were at work side by side: open it with Reopen::team".into()));
        }
        for t in &list {
            let call = self.call_from(&t["call"]);
            let made = if call.name == HELPER { self.make_helper(&call) } else { self.make_child(&call) };
            let mut child = made.map_err(AgentError::BadSnapshot)?;
            let name = t["name"].as_str().unwrap_or("").to_owned();
            child.id = AgentId(t["id"].as_u64().unwrap_or(0) as u32);
            child.crowd.side = Some(name.clone());
            self.lend(&mut child);
            let mut child = Agent::fill(child, &t["agent"]).map_err(AgentError::BadSnapshot)?;
            child.check_host_call();
            if !sealed {
                child.unseal();
            }
            self.take_back(&mut child);
            self.crowd.members.push(Member { agent: Box::new(child), name, call, slot: t["slot"].as_u64().map(|n| n as usize) });
        }
        self.crowd.current = AgentId(v["current"].as_u64().unwrap_or(0) as u32);
        self.crowd.started = v["started"].as_u64().map_or(list.len() as u32, |n| n as u32);
        self.crowd.asking = v["asking"].as_u64().map(|a| AgentId(a as u32));
        self.crowd.claims = v["claims"].as_array().into_iter().flatten().map(|c| Claim { place: c[0].as_str().unwrap_or("").to_owned(), agent: AgentId(c[1].as_u64().unwrap_or(0) as u32), name: c[2].as_str().unwrap_or("").to_owned() }).collect();
        self.crowd.unsettled = v["unsettled_more"].as_array().into_iter().flatten().map(|c| self.call_from(c)).collect();
        if matches!(self.phase, Phase::Waiting) && self.crowd.members.is_empty() && !self.in_batch() {
            return Err(AgentError::BadSnapshot("the lead waits for agents that are not saved".into()));
        }
        Ok(())
    }
}

/// A step that needs the person: these reach them one at a time.
fn asks_person(step: &Step) -> bool {
    match step {
        Step::Approve(_) | Step::HandOver(_) | Step::Question(_) | Step::Plan(_) => true,
        Step::Run(c) => c.ask,
        _ => false,
    }
}

impl Agent {
    /// A helper for this call: the task the model wrote, the host's general instructions, and the
    /// tools it asked for, each one the lead's own. Asking for any other is refused.
    pub(super) fn make_helper(&self, call: &ToolCall) -> Result<Agent, String> {
        let wanted: Vec<String> = match &call.args["tools"] {
            Value::Array(list) => list.iter().map(|t| t.as_str().map(str::to_owned).ok_or_else(|| "tools must be a list of names".to_string())).collect::<Result<_, _>>()?,
            Value::Null => Vec::new(),
            _ => return Err("tools must be a list of names".into()),
        };
        let own: Vec<&Tool> = self.visible().filter(|t| !NOT_FOR_HELPERS.contains(&t.name.as_str())).collect();
        if let Some(more) = wanted.iter().find(|w| !own.iter().any(|t| &t.name == *w)) {
            let names: Vec<&str> = own.iter().map(|t| t.name.as_str()).collect();
            return Err(format!("a helper may have only the lead's own tools, never more, and {more} is not one it may have. It may have: {}", names.join(", ")));
        }
        let tools: Vec<Tool> = own.into_iter().filter(|t| wanted.contains(&t.name)).cloned().collect();
        // The lead's policy and limits, never looser; one piece of work, with nothing to plan.
        let mut cfg = self.cfg.clone();
        cfg.require_plan = false;
        cfg.check_plan_before_final = false;
        cfg.chat = false;
        cfg.look_first = false;
        cfg.small_edits = 0;
        cfg.max_calls = self.cfg.delegate_calls;
        let mut child = Agent::new(cfg, tools);
        child.questions_on = wanted.iter().any(|w| w == ASK_USER);
        child.talk.helper = true;
        child.protocol = self.protocol.clone();
        child.history = self.history.clone();
        child.veil = self.veil.clone();
        Ok(child)
    }
}

/// The name an agent beside the lead is shown by: the specialist's, or the helper's.
fn member_name(call: &ToolCall, number: u32) -> String {
    if call.name == HELPER {
        let given: String = call.args["name"].as_str().unwrap_or("").trim().chars().take(40).collect();
        return if given.is_empty() { format!("helper {number}") } else { given };
    }
    call.args["to"].as_str().unwrap_or("").to_owned()
}

/// What the lead's model is told when an agent it handed work to ends. A helper's result is short.
fn member_text(call: &ToolCall, o: &Outcome) -> String {
    let who = if call.name == HELPER { "helper" } else { "specialist" };
    match &o.stop {
        Stop::Done if call.name == HELPER && o.summary.chars().count() > MAX_HELPER_RESULT => format!("{} (cut here)", o.summary.chars().take(MAX_HELPER_RESULT).collect::<String>()),
        Stop::Done => o.summary.clone(),
        other => format!("Error: the {who} {}", other.label()),
    }
}
