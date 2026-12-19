//! The easy way in: implement [`Host`] and call [`run`]. If you need async, a UI that waits for
//! clicks, or another language, skip this file and drive [`crate::Agent`] step by step.

use crate::agent::{Agent, Event, ModelRequest, Outcome, Step, Stop, DELEGATE};
use crate::gate::{Answer, Ended};
use crate::model::{Reply, Span};
use crate::tool::{Risk, ToolCall, ToolOutput};
use crate::types::{Approval, HandOver, Inspect};
use serde_json::Value;

/// Your app, as the agent sees it. Three things to write.
pub trait Host {
    /// Send the request to your model and return its text. An `Err` ends the task, unless the
    /// error says the request was too long for the model: then it is asked once more with less.
    fn ask_model(&mut self, request: &ModelRequest) -> Result<String, String>;

    /// Like [`Host::ask_model`], with what came with the reply: tool calls made natively (for
    /// [`crate::NativeProtocol`]), what it cost and how long it took. By default it asks
    /// [`Host::ask_model`] for text. A host that writes this one may leave `ask_model` returning
    /// an error.
    fn ask(&mut self, request: &ModelRequest) -> Result<Reply, String> {
        self.ask_model(request).map(|text| Reply::text(&text))
    }

    /// Run a tool. Checking the arguments' meaning is your job here: if they make no sense,
    /// return [`ToolOutput::error`] with a sentence the model can act on.
    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput;

    /// Write a summary of older steps (only asked when `Config::summarize` is on). It is an
    /// ordinary model request, so the default simply uses [`Host::ask_model`].
    fn summarize(&mut self, request: &ModelRequest) -> Result<String, String> {
        self.ask_model(request)
    }

    /// Show the plan to the person. Return false to end the task. Defaults to yes.
    fn approve_plan(&mut self, _plan: &[String]) -> bool {
        true
    }

    /// A tool the policy says needs a yes. Return false to refuse. By default yes, except for
    /// money, deleting and signing, and except when a guard or the data rule made it ask (`call.judged` is set): those
    /// are declined unless you show them to the person.
    fn approve_call(&mut self, call: &ToolCall) -> bool {
        !matches!(call.risk, Risk::Money | Risk::Delete | Risk::Sign) && call.judged.is_none()
    }

    /// Only with extensions: look at what a call is for, as it is now, and give the facts. By
    /// default it cannot, and the call is not made.
    fn inspect(&mut self, _step: &Inspect) -> Result<Value, String> {
        Err("this app cannot look".into())
    }

    /// Only with extensions: show the approval to the person and return their answer, one of
    /// `approval.offers`. By default no.
    fn approve(&mut self, _approval: &Approval) -> Answer {
        Answer::No
    }

    /// Only with extensions: let the person do this part themselves, and say what became of it.
    /// By default it is not done.
    fn hand_over(&mut self, _step: &HandOver) -> Ended {
        Ended::NotDone
    }

    /// Only with extensions, just before an extension's call is carried out: whether the thing is
    /// still as `call.judged.inspected` describes it. If not, it is judged again. Defaults to yes.
    fn still_same(&mut self, _call: &ToolCall) -> bool {
        true
    }

    /// Only after [`Agent::open`]: a call that may have happened before the task was saved. Find
    /// out what became of it. By default nobody knows, and the model is told to look first.
    fn check(&mut self, _call: &ToolCall) -> Ended {
        Ended::Unknown
    }

    /// The model asked the person a question (only when the agent was given
    /// [`Agent::with_questions`]). Return their answer, or `None` when they cannot be asked right
    /// now; the model is then told to carry on with its best judgement.
    fn ask_person(&mut self, _question: &str) -> Option<String> {
        None
    }

    /// What the person said while the agent worked, since the last time this was asked: each goes
    /// to [`Agent::steer`] and is seen at the next step. Asked before every step. By default nothing.
    fn news(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Called for each trace event as it happens. Optional.
    fn event(&mut self, _event: &Event) {}

    /// Called for each request to the model and each tool call, as data: time, tokens, cached
    /// tokens, verdict and result, with no secrets in it ([`crate::Span`]). Optional.
    fn span(&mut self, _span: &Span) {}
}

/// Runs a whole task with a [`Host`]. Blocks until it ends. A `delegate` call is handed to a
/// child agent for that specialist, which shares your host (its model, tools and approvals).
pub fn run(agent: &mut Agent, host: &mut impl Host, task: &str, context: &str) -> Outcome {
    let spans = agent.spans().len();
    let first = agent.start(task, context);
    drive(agent, host, first, 0, spans)
}

/// Carries on a conversation ([`Agent::say`], so the agent needs [`crate::Config::chat`]): the person
/// says something more, and this runs until the agent has finished with it. Events already reported
/// to the host are not reported again.
pub fn say(agent: &mut Agent, host: &mut impl Host, text: &str, context: &str) -> Outcome {
    let seen = agent.trace().len();
    let spans = agent.spans().len();
    let first = agent.say(text, context);
    drive(agent, host, first, seen, spans)
}

fn drive(agent: &mut Agent, host: &mut impl Host, first: Step, already: usize, spans: usize) -> Outcome {
    let mut seen = already;
    let mut spanned = spans;
    let mut step = first;
    loop {
        for text in host.news() {
            agent.steer(&text);
        }
        for e in &agent.trace()[seen..] {
            host.event(e);
        }
        seen = agent.trace().len();
        for s in &agent.spans()[spanned..] {
            host.span(s);
        }
        spanned = agent.spans().len();
        step = match step {
            Step::Ask(req) => match host.ask(&req) {
                Ok(reply) => agent.reply_with(reply),
                Err(why) => agent.model_failed(&why),
            },
            Step::Summarize(req) => match host.summarize(&req) {
                Ok(text) => agent.summary(&text),
                Err(_) => agent.summary_failed(),
            },
            Step::Plan(plan) => {
                let yes = host.approve_plan(&plan);
                agent.approve_plan(yes)
            }
            Step::Question(q) => match host.ask_person(&q) {
                Some(a) => agent.answer(&a),
                None => agent.answer("The person cannot be asked right now. Carry on with your best judgement, or finish and say what is unclear."),
            },
            Step::Run(call) if call.name == DELEGATE => {
                let out = match agent.start_child(&call) {
                    Ok((mut child, first)) => {
                        let outcome = drive(&mut child, host, first, 0, 0);
                        match outcome.stop {
                            Stop::Done => ToolOutput::ok(outcome.summary),
                            other => ToolOutput::error(format!("the specialist {}", other.label())),
                        }
                    }
                    Err(why) => ToolOutput::error(why),
                };
                agent.result(call.id, out)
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
            Step::Check(call) => {
                let ended = host.check(&call);
                agent.settle(call.id, ended).unwrap_or_else(|_| agent.unsupported())
            }
            Step::HandOver(h) => {
                let ended = host.hand_over(&h);
                agent.handed(h.id, ended).unwrap_or_else(|_| agent.unsupported())
            }
            Step::Done(outcome) => {
                for e in &agent.trace()[seen..] {
                    host.event(e);
                }
                for s in &agent.spans()[spanned..] {
                    host.span(s);
                }
                return outcome;
            }
        };
    }
}
