//! 13.6: comparing several agents with one. [`run_side_by_side`] drives an agent as a host that
//! carries out every ready step at the same time would ([`microagent::Agent::ready`]), with any
//! [`Host`]: a [`crate::Rehearsal`], a [`crate::Recorder`] around one, or a [`crate::Player`]. Its
//! [`Rounds`] say how long the run would take, counted in rounds of waiting for the model, which is
//! what agents side by side should save; [`crate::Score`] says what it cost.

use microagent::{Agent, Answer, Outcome, Step, ToolOutput};

use crate::record::{Recorder, Recording};
use crate::redact::Redactor;
use crate::replay::{diff, Player, Replayed};

/// How a run went, round by round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    /// Rounds of steps carried out together.
    pub rounds: u32,
    /// The rounds that waited for the model: the time a run takes, roughly, since a model's reply is
    /// far slower than a tool.
    pub model_rounds: u32,
    /// Requests to the model in all.
    pub requests: u32,
    /// The most steps ready at once.
    pub widest: usize,
}

/// Runs a task, carrying out every ready step in each round, as a host that works side by side
/// does. An agent without a team has one ready step at a time, so it runs as with
/// [`microagent::run`].
pub fn run_side_by_side(agent: &mut Agent, host: &mut impl microagent::Host, task: &str, context: &str) -> (Outcome, Rounds) {
    let mut n = Rounds::default();
    let mut seen = 0;
    let mut step = agent.start(task, context);
    for _ in 0..10_000 {
        if let Step::Done(o) = step {
            report(agent, host, &mut seen);
            return (o, n);
        }
        let list = agent.ready();
        n.rounds += 1;
        n.widest = n.widest.max(list.len());
        let mut asked = false;
        for r in list {
            report(agent, host, &mut seen);
            step = match r.step {
                Step::Ask(req) => {
                    asked = true;
                    n.requests += 1;
                    let _ = agent.focus(r.agent);
                    match host.ask(&req) {
                        Ok(reply) => agent.reply_with(reply),
                        Err(why) => agent.model_failed(&why),
                    }
                }
                Step::Summarize(req) => {
                    asked = true;
                    n.requests += 1;
                    let _ = agent.focus(r.agent);
                    match host.summarize(&req) {
                        Ok(text) => agent.summary(&text),
                        Err(_) => agent.summary_failed(),
                    }
                }
                Step::Plan(plan) => {
                    let yes = host.approve_plan(&plan);
                    agent.approve_plan(yes)
                }
                Step::Question(q) => {
                    let _ = agent.focus(r.agent);
                    let a = host.ask_person(&q).unwrap_or_else(|| "The person cannot be asked right now. Carry on with your best judgement, or finish and say what is unclear.".into());
                    agent.answer(&a)
                }
                Step::Run(call) if call.from_extension() => {
                    if host.still_same(&call) {
                        let out = host.run_tool(&call);
                        agent.result(call.id, out)
                    } else {
                        agent.changed(call.id).unwrap_or_else(|_| agent.unsupported())
                    }
                }
                Step::Run(call) => {
                    let out = if call.ask && !host.approve_call(&call) { ToolOutput::declined() } else { host.run_tool(&call) };
                    agent.result(call.id, out)
                }
                Step::Inspect(s) => {
                    let facts = host.inspect(&s);
                    agent.facts(s.id, facts).unwrap_or_else(|_| agent.unsupported())
                }
                Step::Approve(a) => {
                    let answer = host.approve(&a);
                    agent.decide(a.id, answer).unwrap_or_else(|_| agent.decide(a.id, Answer::No).unwrap_or_else(|_| agent.unsupported()))
                }
                Step::HandOver(h) => {
                    let ended = host.hand_over(&h);
                    agent.handed(h.id, ended).unwrap_or_else(|_| agent.unsupported())
                }
                Step::Check(call) => {
                    let ended = host.check(&call);
                    agent.settle(call.id, ended).unwrap_or_else(|_| agent.unsupported())
                }
                Step::Done(o) => Step::Done(o),
                _ => agent.unsupported(),
            };
        }
        if asked {
            n.model_rounds += 1;
        }
    }
    let o = match agent.stop() {
        Step::Done(o) => o,
        _ => agent.outcome().cloned().expect("a stopped agent has an outcome"),
    };
    (o, n)
}

fn report(agent: &Agent, host: &mut impl microagent::Host, seen: &mut usize) {
    for e in &agent.trace()[*seen..] {
        host.event(e);
    }
    *seen = agent.trace().len();
}

/// [`crate::replay`] for a run recorded side by side: the recording is played back in the same
/// rounds, so each agent gets its own replies again.
pub fn replay_side_by_side(rec: &Recording, agent: &mut Agent) -> (Replayed, Rounds) {
    let mut host = Recorder::new(Player::new(rec), &rec.task, &rec.context, Redactor::new());
    let (outcome, rounds) = run_side_by_side(agent, &mut host, &rec.task, &rec.context);
    let (recording, player) = host.finish(&outcome, agent.spans());
    let differences = diff(&rec.lines(), &recording.lines());
    (Replayed { recording, outcome, differences, misses: player.misses }, rounds)
}
