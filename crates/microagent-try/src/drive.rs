//! The host's loop: one `match` on the agent's `Step`, printing each one. Every scenario but the
//! JSON one uses it, so this is the file to read first. It is what a real host writes, with the
//! fake world in place of the real browser, disk or server.

use microagent::{Agent, Answer, Approval, Level, Step, ToolCall, ToolOutput};
use serde_json::Value;

use crate::brain::Brain;
use crate::person::{Card, Person};

/// The fake world a scenario's tools act on: what the host's driver would do.
pub trait World {
    /// The facts about the thing a call is for, as it is now (`Step::Inspect`).
    fn inspect(&mut self, tool: &str, args: &Value) -> Result<Value, String>;
    /// Carries out a call the gate let through (`Step::Run`).
    fn run(&mut self, call: &ToolCall) -> ToolOutput;
}

/// One ask, as it was shown and answered.
#[derive(Clone, Debug)]
pub struct Asked {
    pub tool: String,
    pub title: String,
    /// The gate's level: `Ask` (a permission could cover it) or `EveryTime`.
    pub level: Option<Level>,
    pub offers: Vec<Answer>,
    pub answer: Answer,
}

impl Asked {
    /// Asks every time: no permission can cover it, so only "once" and "no" are offered.
    pub fn every_time(&self) -> bool {
        !self.offers.contains(&Answer::Task) && !self.offers.contains(&Answer::Always)
    }
}

/// What happened in a scenario, for its last lines and for the crate's tests.
#[derive(Clone, Debug, Default)]
pub struct Played {
    pub asked: Vec<Asked>,
    /// Every tool the host carried out, in order.
    pub ran: Vec<String>,
    /// Every hand-over's title.
    pub handed: Vec<String>,
    /// Every `Step::Check` (a call that may have happened before a restart).
    pub checked: Vec<String>,
    /// The model's last words, or why the task stopped.
    pub summary: String,
    /// A plugin install the person refused, or other early ends.
    pub ended_early: Option<String>,
}

/// Cuts a long text for one line on screen.
pub fn cut(text: &str, most: usize) -> String {
    let one_line = text.replace('\n', " | ");
    if one_line.chars().count() > most {
        one_line.chars().take(most).collect::<String>() + "..."
    } else {
        one_line
    }
}

/// Prints one labelled line, with the label in a column of its own.
pub fn line(label: &str, text: &str) {
    println!("  {label:<10}{text}");
}

/// Shows an ask and lets the person answer it. The same card is built from a native step and
/// from a JSON message.
pub fn ask_person(person: &mut Person, card: &Card) -> Answer {
    let every = !card.offers.contains(&Answer::Task) && !card.offers.contains(&Answer::Always);
    line("approve", &format!("{} at {}{}", card.title, card.place, if every { "  (asks every time)" } else { "" }));
    println!("            why: {}", card.why);
    if !card.effects.is_empty() {
        println!("            effects: {}", card.effects.join(", "));
    }
    for (name, value) in &card.facts {
        println!("            {name}: {}", cut(value, 120));
    }
    person.decide(card)
}

pub fn card_of(a: &Approval) -> Card {
    let j = &a.judged.judgement;
    Card {
        title: j.title.clone(),
        place: j.place.clone(),
        why: a.why.clone(),
        effects: j.effects.iter().map(|e| e.name().to_owned()).collect(),
        facts: j.facts.iter().map(|f| (f.name.clone(), f.value.clone())).collect(),
        offers: a.offers.clone(),
    }
}

/// Drives the agent until the task is done, or until `stop_at` says to stop at a step (which is
/// then returned without being answered).
pub fn drive(agent: &mut Agent, mut step: Step, world: &mut dyn World, brain: &mut Brain, person: &mut Person, played: &mut Played, stop_at: &dyn Fn(&Step) -> bool) -> Step {
    // The call the person last said yes to, to tell their yes from a permission on screen.
    let mut said_yes: Option<u32> = None;
    for _ in 0..200 {
        if stop_at(&step) {
            return step;
        }
        step = match step {
            // The model's turn: send the request, give back its reply (or say the call failed).
            Step::Ask(req) => match brain.answer(&req.system, &req.prompt, req.max_tokens) {
                Ok(reply) => {
                    line("model", &cut(&reply.text, 110));
                    agent.reply_with(reply)
                }
                Err(why) => {
                    line("model", &format!("failed: {why}"));
                    agent.fail(&why)
                }
            },
            // The plan, and the permissions it would give for the task, if it named its places.
            Step::Plan(steps) => {
                line("plan", "the model proposes:");
                for (i, s) in steps.iter().enumerate() {
                    println!("            {}. {s}", i + 1);
                }
                let perms = agent.plan_permissions().to_vec();
                for g in &perms {
                    println!("            permission for the task: {} at {} ({})", g.extension, g.place, g.effects.iter().map(|e| e.name()).collect::<Vec<_>>().join(", "));
                }
                let (yes, with) = person.plan(!perms.is_empty());
                agent.approve_plan_with(yes, with)
            }
            // Look at the thing a call is for, now, and report the facts the judge needs.
            Step::Inspect(s) => {
                let facts = world.inspect(&s.tool, &s.args);
                line("inspect", &format!("{} {} -> {}", s.tool, cut(&s.args.to_string(), 60), cut(&facts.clone().unwrap_or_else(|e| Value::String(format!("error: {e}"))).to_string(), 70)));
                agent.facts(s.id, facts).expect("the step it asked for")
            }
            // The gate says this needs the person's yes. Only the offered answers are allowed.
            Step::Approve(a) => {
                let card = card_of(&a);
                let answer = ask_person(person, &card);
                played.asked.push(Asked { tool: a.judged.tool.clone(), title: card.title.clone(), level: Some(a.judged.verdict.level), offers: a.offers.clone(), answer });
                said_yes = (answer != Answer::No).then_some(a.call);
                agent.decide(a.id, answer).expect("an offered answer")
            }
            // This part is the person's own, such as a card number. The agent never sees it.
            Step::HandOver(h) => {
                let j = &h.judged.judgement;
                line("hand_over", &format!("{} at {}: only the person may fill in {}", j.title, j.place, j.secret.join(", ")));
                played.handed.push(j.title.clone());
                let ended = person.hand_over();
                agent.handed(h.id, ended).expect("the step it asked for")
            }
            // A host tool the policy says needs a yes (`call.ask`): ask here, before running it.
            Step::Run(call) if call.ask => {
                let card = Card { title: call.summary.clone(), place: "this app".into(), why: "your policy asks before this kind of tool runs".into(), offers: vec![Answer::Once, Answer::No], ..Card::default() };
                let answer = ask_person(person, &card);
                played.asked.push(Asked { tool: call.name.clone(), title: card.title, level: None, offers: card.offers, answer });
                if answer == Answer::No {
                    agent.result(call.id, ToolOutput::declined())
                } else {
                    let out = world.run(&call);
                    line("run", &format!("{} {} (you said yes) -> {}", call.name, cut(&call.args.to_string(), 60), cut(&out.text, 60)));
                    played.ran.push(call.name.clone());
                    agent.result(call.id, out)
                }
            }
            // The gate let it through: carry it out.
            Step::Run(call) => {
                let level = match &call.judged {
                    None => "a host tool",
                    Some(j) if j.verdict.level == Level::Free => "free",
                    Some(_) if said_yes == Some(call.call) => "you said yes",
                    Some(_) => "covered by a permission",
                };
                let out = world.run(&call);
                line("run", &format!("{} {} ({level}) -> {}", call.name, cut(&call.args.to_string(), 60), cut(&out.text, 60)));
                played.ran.push(call.name.clone());
                agent.result(call.id, out)
            }
            // After a restart: this call was handed to the host before, so it may have happened.
            // It is never run again by itself. Here the host cannot tell, so it says "unknown".
            Step::Check(call) => {
                line("check", &format!("{} may have happened before the restart: not run again; the host says it does not know", call.name));
                played.checked.push(call.name.clone());
                agent.settle(call.id, microagent::Ended::Unknown).expect("the step it asked for")
            }
            Step::Done(o) => {
                line("done", &format!("{} ({}, {} calls)", cut(&o.summary, 100), o.stop.label(), o.calls));
                played.summary = o.summary.clone();
                return Step::Done(o);
            }
            // A step this host does not know: the careful answer, which never means yes.
            _ => agent.unsupported(),
        };
    }
    panic!("the agent did not stop")
}

/// Starts a task and drives it to the end.
pub fn play(agent: &mut Agent, task: &str, world: &mut dyn World, brain: &mut Brain, person: &mut Person) -> Played {
    line("task", task);
    let mut played = Played::default();
    let first = agent.start(task, "");
    drive(agent, first, world, brain, person, &mut played, &|_| false);
    played
}
