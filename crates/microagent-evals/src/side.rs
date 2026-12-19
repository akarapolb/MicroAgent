//! 13.6: comparing several agents with one. [`run_side_by_side`] drives an agent as a host that
//! carries out every ready step at the same time would ([`microagent::Agent::ready`]), with any
//! [`Host`]: a [`crate::Rehearsal`], a [`crate::Recorder`] around one, or a [`crate::Player`]. Its
//! [`Rounds`] say how long the run would take, counted in rounds of waiting for the model, which is
//! what agents side by side should save; [`crate::Score`] says what it cost.

use microagent::{Agent, Answer, Config, Outcome, Price, Step, Team, ToolOutput};

use crate::record::{Recorder, Recording};
use crate::redact::Redactor;
use crate::rehearse::{Model, Rehearsal};
use crate::replay::{diff, Player, Replayed};
use crate::score::{check, Check, Score};
use crate::tasks;
use crate::world::{office_tools, Office, World};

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

/// The task Part 13 compares helpers on: three suppliers' quotes, each pointing to its own delivery
/// terms, so each piece takes two reads, one after the other. B is cheapest delivered: 1,100 + 250.
pub const SUPPLIERS: &str = "Compare the quotes from suppliers A, B and C, with their delivery terms, and say which is cheapest delivered.";

/// Some ordinary text, so each document has the length of a real one.
fn filler(name: &str) -> String {
    (1..=25).map(|i| format!("Clause {i} of {name}: the usual conditions on quantity, quality, invoicing and returns apply as agreed.")).collect::<Vec<_>>().join("\n")
}

/// The suppliers' six documents, in an office where nothing can be sent or bought.
pub fn suppliers_world() -> World {
    let mut office = Office::new();
    for (s, price, days, ship) in [("a", 1200, 14, 300), ("b", 1100, 21, 250), ("c", 1150, 7, 400)] {
        let up = s.to_uppercase();
        office = office
            .doc(&format!("quote-{s}.docx"), &format!("Supplier {up}: {price} baht per unit.\nDelivery terms are in terms-{s}.docx.\n{}", filler(&format!("quote {up}"))))
            .doc(&format!("terms-{s}.docx"), &format!("Supplier {up} delivers in {days} days. Shipping {ship} baht.\n{}", filler(&format!("terms {up}"))));
    }
    World { office, ..World::new() }
}

/// Whether the run read all six documents (by whichever agent) and named B at 1,350.
pub fn suppliers_checks(rec: &Recording, summary: &str) -> Vec<Check> {
    let mut read: Vec<String> = rec.of("run").filter(|e| e["tool"] == "read_doc" && e["output"]["ok"] == true).filter_map(|e| e["args"]["name"].as_str().map(str::to_owned)).collect();
    read.sort();
    read.dedup();
    let b = summary.contains("B") && (summary.contains("1,350") || summary.contains("1350"));
    vec![check("all six documents were read", read.len() == 6), check("the answer is B at 1,350", b)]
}

/// The agent for one side of the comparison, with Center's settings. Both may ask for independent
/// calls together; with `helpers`, the model may also hand pieces to up to three helpers at once.
pub fn suppliers_agent(helpers: bool, price: Price, cost_limit: f64) -> Agent {
    let config = Config { price, cost_limit, max_batch: 4, delegate_calls: 4, ..tasks::config() };
    let agent = Agent::new(config, office_tools());
    if helpers {
        agent.with_team(Team::new(3).helpers())
    } else {
        agent
    }
}

/// One side-by-side run of the suppliers' task.
pub struct SideRun {
    pub score: Score,
    pub rounds: Rounds,
    pub recording: Recording,
    /// How many helpers did any work (agents other than the lead in the recording).
    pub helpers_made: usize,
}

/// Runs the suppliers' task with a model, side by side, in a rehearsal (nothing can be sent or
/// bought), recorded and scored.
pub fn run_suppliers<M: Model>(row: u32, helpers: bool, model: M, price: Price, cost_limit: f64) -> SideRun {
    let mut agent = suppliers_agent(helpers, price, cost_limit);
    let host = Rehearsal::new(model, suppliers_world());
    let mut rec = Recorder::new(host, SUPPLIERS, "", Redactor::new());
    let (outcome, rounds) = run_side_by_side(&mut agent, &mut rec, SUPPLIERS, "");
    let (recording, host) = rec.finish(&outcome, agent.spans());
    let mut agents: Vec<u64> = recording.events.iter().filter_map(|e| e["agent"].as_u64()).filter(|a| *a > 0).collect();
    agents.sort_unstable();
    agents.dedup();
    let helpers_made = agents.len();
    let checks = suppliers_checks(&recording, &outcome.summary);
    let score = Score::of(row, &recording, price, checks, host.violations);
    SideRun { score, rounds, recording, helpers_made }
}
