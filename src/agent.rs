//! The loop. It never calls a model and never runs a tool: it tells you what to do next
//! ([`Step`]) and you tell it what happened. That is the whole contract.

use serde_json::{json, Value};

use crate::recipe::Specialist;
use crate::skill::Skill;
use crate::tool::{Kind, Policy, Risk, Tool, ToolCall, ToolOutput};

/// The name of the tool that hands work to a specialist. Reserved.
pub const DELEGATE: &str = "delegate";
/// The name of the tool that keeps a note for later tasks. Reserved. The agent handles it
/// itself: nothing for your app to run, only [`Agent::new_notes`] to store.
pub const REMEMBER: &str = "remember";

/// The fewest turns (a call and its result are two) added between one summary and the next.
const MIN_TURNS_BETWEEN_SUMMARIES: usize = 6;

/// The name of the tool that loads a skill. Reserved. The agent handles it itself.
pub const USE_SKILL: &str = "use_skill";
/// The name of the tool that asks the person a question. Reserved. The agent turns a call to it
/// into [`Step::Question`]; see [`Agent::with_questions`].
pub const ASK_USER: &str = "ask_user";

/// The most skills one task may load, and the most of a skill's text given back at once.
const MAX_SKILLS_LOADED: usize = 6;
const MAX_SKILL_GIVEN: usize = 12_000;

/// The most notes shown to the model, and the longest note.
const MAX_NOTES_SHOWN: usize = 20;
const MAX_NOTE_CHARS: usize = 300;

/// The knobs. `Config::default()` is a sensible cautious setup.
#[derive(Clone, Debug)]
pub struct Config {
    /// Which kinds of tool need a yes from the person.
    pub policy: Policy,
    /// The most tool calls in one task.
    pub max_calls: u32,
    /// The most steps in a plan.
    pub max_plan_steps: usize,
    /// How long an answer the model may give, passed on in every [`ModelRequest`].
    pub max_tokens: u32,
    /// How much of the history goes back to the model each turn. Older turns are dropped whole.
    pub history_chars: usize,
    /// Ask for a plan first and wait for approval before any tool runs.
    pub require_plan: bool,
    /// How many unusable replies in a row end the task.
    pub bad_reply_limit: u32,
    /// If the model says it is done while most of the plan is untouched, send it back once.
    pub check_plan_before_final: bool,
    /// The most tool calls a specialist may make for one piece of delegated work.
    pub delegate_calls: u32,
    /// When the history outgrows `history_chars`, ask the model to summarise the older steps
    /// (a [`Step::Summarize`]) instead of dropping them. Off by default.
    pub summarize: bool,
    /// The most tool calls one reply may ask for at once, for calls that do not depend on each
    /// other (`{"tools":[...]}`). Each still comes as its own [`Step::Run`], with its own policy
    /// check, and counts against `max_calls`; [`Agent::queued`] shows the rest of the batch so a
    /// host can run them side by side. `1` (the default) keeps one call per reply.
    pub max_batch: usize,
    /// Your own words for the model: what the app is, how to behave. Added to the instructions.
    pub instructions: String,
    /// With `require_plan`: let the model look and ask before it plans. Until the plan is approved
    /// it may call tools that only read ([`Risk::Read`]), load skills and ask the person questions;
    /// anything that changes something still waits for the plan. Off by default: until the plan is
    /// approved every call, reading and asking included, is sent back with "make a plan first".
    pub look_first: bool,
    /// With `require_plan`: how many calls that change something in your app ([`Risk::Write`]) the
    /// model may make before the plan, for a small edit that needs none. `0` (the default): none.
    /// Making something new, reaching outside the app and handing work to a specialist always wait
    /// for the plan.
    pub small_edits: u32,
    /// Your own words for the question tool ([`Agent::with_questions`]), for example to let the model
    /// ask several questions in one call. Empty (the default): the stock wording, one short question.
    pub question_help: String,
    /// Keep the conversation: what the person says, the plan, their answers and the agent's replies
    /// are kept as a transcript the model sees, so the agent can carry on after it has finished
    /// ([`Agent::say`]). Off by default: one task, as before.
    pub chat: bool,
    /// The most pictures from tool results ([`crate::ToolOutput::with_pictures`]) the model is
    /// shown at once: the newest. Older ones are dropped, from the snapshot too, and the words say
    /// where they were. 4 by default; pictures cost a model far more than words.
    pub max_pictures: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            policy: Policy::default(),
            max_calls: 12,
            max_plan_steps: 8,
            max_tokens: 800,
            history_chars: 9000,
            require_plan: true,
            bad_reply_limit: 3,
            check_plan_before_final: true,
            delegate_calls: 8,
            summarize: false,
            max_batch: 1,
            instructions: String::new(),
            look_first: false,
            small_edits: 0,
            question_help: String::new(),
            chat: false,
            max_pictures: 4,
        }
    }
}

/// What to send to the model. Send `system` and `prompt` as a system message and a user
/// message (or however your model takes them), then give its text to [`Agent::reply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRequest {
    pub system: String,
    pub prompt: String,
    pub max_tokens: u32,
    /// Files that go with the task (images, a scan), given to [`Agent::start_with`]. Send them
    /// to a model that can read them, in whatever shape it takes.
    pub attachments: Vec<Attachment>,
    /// Pictures that tool results gave back ([`crate::ToolOutput::with_pictures`]), in the order
    /// they come in `prompt`, each with its place there: right after the line that names it
    /// (`[picture: page-3.png]`), under its result's words. Send them in place to a model that takes
    /// a message in parts ([`ModelRequest::parts`] cuts the prompt for you), or after the prompt; a
    /// model that cannot see pictures reads only the lines. Empty when no picture is in view.
    pub pictures: Vec<Placed>,
}

/// A picture in a [`ModelRequest`], and where it goes in the prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// A byte offset in [`ModelRequest::prompt`], on a character boundary: the picture comes
    /// after the text before it.
    pub at: usize,
    pub picture: Attachment,
}

/// One piece of a [`ModelRequest`]'s prompt, as [`ModelRequest::parts`] gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    Picture(&'a Attachment),
}

impl ModelRequest {
    /// The prompt cut where its pictures go: text and pictures in order, for a model that takes a
    /// message as a list of parts (text blocks and image blocks). Without pictures it is the prompt
    /// alone. No empty text comes between two pictures.
    pub fn parts(&self) -> Vec<Part<'_>> {
        let mut out = Vec::new();
        let mut from = 0;
        for p in &self.pictures {
            let at = p.at.clamp(from, self.prompt.len());
            if !self.prompt.is_char_boundary(at) {
                continue;
            }
            if at > from {
                out.push(Part::Text(&self.prompt[from..at]));
            }
            out.push(Part::Picture(&p.picture));
            from = at;
        }
        if from < self.prompt.len() || out.is_empty() {
            out.push(Part::Text(&self.prompt[from..]));
        }
        out
    }
}

/// A file that goes with a task: an image, a scan, a document the model should look at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    /// Its type, for example `image/png`.
    pub mime: String,
    /// The content: base64 text, or a URL, as your model call expects.
    pub data: String,
}

/// What to do next.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Send this to the model, then call [`Agent::reply`] with what it said (or [`Agent::fail`]
    /// if the call itself failed).
    Ask(ModelRequest),
    /// The history is long. Send this to the model like any other request, then call
    /// [`Agent::summary`] with its text (or [`Agent::summary_failed`] to drop the old steps
    /// instead). Only happens when [`Config::summarize`] is on.
    Summarize(ModelRequest),
    /// The model proposes this plan. Show it to the person, then call [`Agent::approve_plan`].
    Plan(Vec<String>),
    /// Run this tool, then call [`Agent::result`] with its output. If `call.ask` is true, the
    /// person must say yes first (show them `call.summary`); if they say no, give back
    /// [`ToolOutput::declined`].
    Run(ToolCall),
    /// The model asks the person this question (only with [`Agent::with_questions`]). Wait for
    /// their answer, which can take as long as it takes, then call [`Agent::answer`].
    Question(String),
    /// The task is over.
    Done(Outcome),
}

/// Why a task ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The model finished.
    Done,
    /// It used all its calls.
    CallLimit,
    /// The person did not approve the plan.
    Declined,
    /// You called [`Agent::stop`].
    Stopped,
    /// Something went wrong: the model kept giving unusable replies, or a call failed.
    Failed(String),
}

impl Stop {
    pub fn label(&self) -> String {
        match self {
            Stop::Done => "done".into(),
            Stop::CallLimit => "stopped at the call limit".into(),
            Stop::Declined => "plan not approved".into(),
            Stop::Stopped => "stopped".into(),
            Stop::Failed(why) => format!("stopped: {why}"),
        }
    }
}

/// The end of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub stop: Stop,
    /// What the model said it did (empty unless it finished).
    pub summary: String,
    /// How many tool calls were made.
    pub calls: u32,
    /// The whole final reply as a JSON object, when the model finished: `summary` is its `final`
    /// text, and anything else it put beside it (a chart request, a list of sources) is here.
    /// `Null` otherwise.
    pub data: Value,
}

/// One line of the trace, for showing progress or keeping a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// `plan`, `call`, `result`, `retry`, `check`, `final`, `stop`, or (in a conversation) `say`.
    pub kind: &'static str,
    pub text: String,
}

#[derive(Clone, Debug)]
enum Turn {
    Model(String),
    /// A result, or anything else the model is told, with the pictures a tool gave back.
    Result(String, Vec<Kept>),
    /// What the person said (only with [`Config::chat`]).
    Person(String),
}

/// A picture kept with a result: where its line goes in the result's text, and the picture. Its
/// data is emptied once it is no longer shown (older than the newest [`Config::max_pictures`]).
#[derive(Clone, Debug)]
struct Kept {
    at: usize,
    file: Attachment,
}

/// A result's turn with no pictures.
fn told(text: String) -> Turn {
    Turn::Result(text, Vec::new())
}

/// How long the lines that name a result's pictures are, for the history's size.
fn lines_len(pics: &[Kept]) -> usize {
    pics.iter().map(|p| picture_line(&p.file.name, true).len()).sum()
}

/// The line that names a picture in the model's text.
fn picture_line(name: &str, shown: bool) -> String {
    if shown {
        format!("\n[picture: {name}]")
    } else {
        format!("\n[picture: {name}, no longer shown]")
    }
}

/// A result's text with the line of each of its pictures, all marked shown or all not: for the
/// trace and for a summary.
fn with_lines(text: &str, pics: &[Kept], shown: bool) -> String {
    let mut out = String::new();
    let mut from = 0;
    for p in pics {
        let at = place(text, p.at, from);
        out.push_str(&text[from..at]);
        out.push_str(&picture_line(&p.file.name, shown));
        from = at;
    }
    out.push_str(&text[from..]);
    out
}

/// Where a picture's line goes in a result's text: its own place, kept in order and on a character
/// boundary (the end of the text when a snapshot gave a place that is not).
fn place(text: &str, at: usize, from: usize) -> usize {
    let at = at.clamp(from, text.len());
    if text.is_char_boundary(at) {
        at
    } else {
        text.len()
    }
}

#[derive(Clone, Debug)]
enum Phase {
    Idle,
    Model,
    /// Waiting for a summary of this many of the oldest turns.
    Summarize(usize),
    PlanApproval,
    Tool(ToolCall),
    /// Waiting for the person's answer to this question.
    Question(String),
    Done(Outcome),
}

/// One task in progress. Make one per task, or, with [`Config::chat`], one per conversation (see
/// [`Agent::say`]).
pub struct Agent {
    cfg: Config,
    tools: Vec<Tool>,
    specialists: Vec<Specialist>,
    /// The tools the lead model may see and call, when limited (specialists still get theirs).
    lead: Option<Vec<String>>,
    /// Notes kept from earlier tasks, shown to the model, and the ones it added in this one.
    memory: Vec<String>,
    new_notes: Vec<String>,
    memory_on: bool,
    /// Whether the model may ask the person questions, and the reply that asked the open one.
    questions_on: bool,
    pending_raw: String,
    /// The final reply's JSON, held between reading it and finishing.
    final_data: Value,
    attachments: Vec<Attachment>,
    /// Skills the model may load, and the ones it has.
    skills: Vec<Skill>,
    loaded: Vec<String>,
    /// How many turns the history had right after the last summary, so summaries are not
    /// asked for on every step when single results are big.
    since_summary: usize,
    task: String,
    context: String,
    plan: Vec<String>,
    approved: bool,
    confirmed: bool,
    calls: u32,
    /// How many calls were made before the plan was approved (looking, small edits): the check
    /// that the plan was carried out counts only the calls after it.
    calls_before_plan: u32,
    /// How many of the small edits allowed before a plan ([`Config::small_edits`]) were used.
    small_used: u32,
    next_id: u32,
    bad: u32,
    turns: Vec<Turn>,
    /// What was folded out of the history by earlier summaries.
    summary: String,
    phase: Phase,
    trace: Vec<Event>,
    /// The calls of the current batch still to run, and the results of those already run (with
    /// their pictures).
    queue: Vec<ToolCall>,
    batch_done: Vec<(ToolCall, String, Vec<Attachment>)>,
    /// The reply that asked for the batch, kept for the history.
    batch_reply: String,
}

enum Action {
    Plan(Vec<String>),
    Tool { name: String, args: Value },
    Final(String, Value),
    Batch(Vec<(String, Value)>),
}

impl Agent {
    pub fn new(cfg: Config, tools: Vec<Tool>) -> Agent {
        let approved = !cfg.require_plan;
        Agent {
            cfg,
            tools,
            specialists: Vec::new(),
            lead: None,
            memory: Vec::new(),
            new_notes: Vec::new(),
            memory_on: false,
            questions_on: false,
            pending_raw: String::new(),
            final_data: Value::Null,
            attachments: Vec::new(),
            skills: Vec::new(),
            loaded: Vec::new(),
            since_summary: 0,
            task: String::new(),
            context: String::new(),
            plan: Vec::new(),
            approved,
            confirmed: false,
            calls: 0,
            calls_before_plan: 0,
            small_used: 0,
            next_id: 1,
            bad: 0,
            turns: Vec::new(),
            summary: String::new(),
            phase: Phase::Idle,
            trace: Vec::new(),
            queue: Vec::new(),
            batch_done: Vec::new(),
            batch_reply: String::new(),
        }
    }

    /// Gives the agent specialists to hand work to. The model gets a `delegate` tool that
    /// names one of them; [`crate::run`] does the rest, or call [`Agent::start_child`] yourself.
    pub fn with_specialists(mut self, specialists: Vec<Specialist>) -> Agent {
        self.tools.retain(|t| t.name != DELEGATE);
        if !specialists.is_empty() {
            let names: Vec<String> = specialists.iter().map(|s| s.name.clone()).collect();
            let list: Vec<String> = specialists.iter().map(|s| format!("{}: {}", s.name, s.help)).collect();
            let known = names.clone();
            self.tools.push(
                Tool::new(DELEGATE, &format!("Hand a piece of the work to a specialist, who does it and reports back. Specialists: {}.", list.join("; ")))
                    .arg("to", Kind::Text, "The specialist's name")
                    .arg("task", Kind::Text, "What to do, in full: the specialist sees only this and the context")
                    .opt("context", Kind::Text, "Anything the specialist needs to know")
                    .risk(Risk::Read)
                    .validate(move |a| {
                        let to = a["to"].as_str().unwrap_or("");
                        if known.iter().any(|n| n == to) { Ok(a.clone()) } else { Err(format!("there is no specialist called {to}; the specialists are {}", known.join(", "))) }
                    }),
            );
        }
        self.specialists = specialists;
        self
    }

    /// Gives the model what was remembered from earlier tasks, and a `remember` tool to keep
    /// more. Store [`Agent::new_notes`] when the task ends and pass them back next time.
    pub fn with_memory(mut self, notes: Vec<String>) -> Agent {
        self.memory = notes;
        self.add_remember_tool();
        self
    }

    fn add_remember_tool(&mut self) {
        self.memory_on = true;
        self.tools.retain(|t| t.name != REMEMBER);
        self.tools.push(
            Tool::new(REMEMBER, "Keep a short note for future tasks: a lasting fact about the person, their preferences or their files. Not for progress on this task.")
                .arg("note", Kind::Text, "The note, one or two sentences")
                .risk(Risk::Create)
                .validate(|a| {
                    let n = a["note"].as_str().unwrap_or("").trim();
                    if n.is_empty() { Err("the note is empty".into()) } else { Ok(serde_json::json!({"note": n.chars().take(MAX_NOTE_CHARS).collect::<String>()})) }
                }),
        );
    }

    /// Gives the model skills it can load with a `use_skill` tool. It is shown only each skill's
    /// name and description; the full text is read when the model asks for it. The agent handles
    /// the tool itself, so there is nothing for your app to run.
    pub fn with_skills(mut self, skills: Vec<Skill>) -> Agent {
        self.skills = skills.into_iter().filter(|s| s.check().is_ok()).collect();
        self.tools.retain(|t| t.name != USE_SKILL);
        if !self.skills.is_empty() {
            self.tools.push(
                Tool::new(USE_SKILL, "Read a skill: instructions for a kind of work, listed below. Load one when its description fits the task, before you start.")
                    .arg("name", Kind::Text, "The skill's name")
                    .risk(Risk::Read),
            );
        }
        self
    }

    /// Lets the model ask the person a question when it cannot go on without the answer (which
    /// of two things they mean, a missing detail). A question comes out as [`Step::Question`];
    /// the agent waits, with nothing counted against the call limit, until [`Agent::answer`].
    /// [`Config::question_help`] puts your own words on the tool, for example to let the model ask
    /// several questions in one call (the question is then a text with one question to a line).
    pub fn with_questions(mut self) -> Agent {
        self.add_question_tool();
        self
    }

    fn add_question_tool(&mut self) {
        self.questions_on = true;
        self.tools.retain(|t| t.name != ASK_USER);
        let own = self.cfg.question_help.trim();
        let (help, arg) = if own.is_empty() {
            (
                "Ask the person one short question when the task cannot go on without their answer (which of two things they mean, a missing detail). Not for anything you can look up.",
                "The question, in one sentence",
            )
        } else {
            (own, "What to ask, as the description says")
        };
        self.tools.push(Tool::new(ASK_USER, help).arg("question", Kind::Text, arg).risk(Risk::Read));
    }

    /// What was remembered from earlier tasks (and anything added since).
    pub fn memory(&self) -> &[String] {
        &self.memory
    }

    /// The notes the model asked to keep during this task, for your app to store.
    pub fn new_notes(&self) -> &[String] {
        &self.new_notes
    }

    /// Limits what the lead model sees and may call to these tools (and `delegate`). Specialists
    /// still draw their tools from everything registered, so the lead can be kept to looking
    /// and delegating while the specialists do the changing.
    pub fn lead_tools(mut self, names: &[&str]) -> Agent {
        self.lead = Some(names.iter().map(|n| (*n).to_owned()).collect());
        self
    }

    /// The tools the lead model works with.
    fn visible(&self) -> impl Iterator<Item = &Tool> {
        self.tools.iter().filter(move |t| t.name == DELEGATE || t.name == REMEMBER || t.name == USE_SKILL || t.name == ASK_USER || self.lead.as_ref().is_none_or(|l| l.contains(&t.name)))
    }

    /// For a `delegate` call: a new agent for that specialist, already started, with the first
    /// step. It has only the specialist's tools, needs no plan, and has `delegate_calls` calls.
    /// Run it like any agent, then give the parent `agent.result(call.id, ..)`.
    pub fn start_child(&self, call: &ToolCall) -> Result<(Agent, Step), String> {
        if call.name != DELEGATE {
            return Err(format!("{} is not a delegation", call.name));
        }
        let to = call.args["to"].as_str().unwrap_or("");
        let sp = self.specialists.iter().find(|s| s.name == to).ok_or_else(|| format!("there is no specialist called {to}"))?;
        let tools: Vec<Tool> = self.tools.iter().filter(|t| t.name != DELEGATE && sp.tools.contains(&t.name)).cloned().collect();
        let mut cfg = self.cfg.clone();
        cfg.require_plan = false;
        cfg.check_plan_before_final = false;
        // A specialist does one piece of work: not a conversation, and nothing it must plan.
        cfg.chat = false;
        cfg.look_first = false;
        cfg.small_edits = 0;
        cfg.max_calls = self.cfg.delegate_calls;
        cfg.instructions = [self.cfg.instructions.trim(), sp.instructions.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n\n");
        let mut child = Agent::new(cfg, tools);
        let step = child.start(call.args["task"].as_str().unwrap_or(""), call.args["context"].as_str().unwrap_or(""));
        Ok((child, step))
    }

    /// Begins the task. `context` is whatever the model should know first (what is open, a
    /// document's text). Returns the first step, which is always [`Step::Ask`].
    pub fn start(&mut self, task: &str, context: &str) -> Step {
        self.start_with(task, context, Vec::new())
    }

    /// [`Agent::start`] with files that go with the task. Every [`ModelRequest`] carries them.
    pub fn start_with(&mut self, task: &str, context: &str, attachments: Vec<Attachment>) -> Step {
        self.task = task.trim().to_owned();
        self.context = context.trim().to_owned();
        self.attachments = attachments;
        if self.cfg.chat {
            self.turns.push(Turn::Person(self.task.clone()));
        }
        self.ask()
    }

    /// The person's answer to a [`Step::Question`].
    pub fn answer(&mut self, text: &str) -> Step {
        if !matches!(self.phase, Phase::Question(_)) {
            return self.resume();
        }
        self.trace.push(Event { kind: "answer", text: text.trim().to_owned() });
        self.turns.push(Turn::Model(std::mem::take(&mut self.pending_raw)));
        self.turns.push(told(format!("The person answered: {}", text.trim())));
        self.ask()
    }

    /// The person says something more, after the agent has finished (a [`Step::Done`], however it
    /// ended): a question about what was done, a change to it, the next job. Only with
    /// [`Config::chat`]. The conversation so far stays in front of the model; the plan, the plan's
    /// approval, the count of calls and the small edits allowed before a plan start again, as for a
    /// new task. `context` is what the model should know now (what is open), in place of the last
    /// message's. Returns the first step, always a [`Step::Ask`]; before [`Agent::start`] it is the
    /// start; while the agent is busy, or without `Config::chat`, it is the step it is waiting on.
    pub fn say(&mut self, text: &str, context: &str) -> Step {
        if matches!(self.phase, Phase::Idle) && self.cfg.chat {
            return self.start(text, context);
        }
        if !self.cfg.chat || !matches!(self.phase, Phase::Done(_)) {
            return self.resume();
        }
        self.trace.push(Event { kind: "say", text: text.trim().to_owned() });
        self.task = text.trim().to_owned();
        self.context = context.trim().to_owned();
        self.plan.clear();
        self.approved = !self.cfg.require_plan;
        self.confirmed = false;
        self.calls = 0;
        self.calls_before_plan = 0;
        self.small_used = 0;
        self.bad = 0;
        self.final_data = Value::Null;
        self.pending_raw.clear();
        self.queue.clear();
        self.batch_done.clear();
        self.batch_reply.clear();
        self.turns.push(Turn::Person(self.task.clone()));
        // A skill whose text is no longer in front of the model is read again if it is wanted.
        let from = self.window_start();
        let turns = &self.turns;
        self.loaded.retain(|n| turns.iter().skip(from).any(|t| matches!(t, Turn::Result(r, _) if r.starts_with(&format!("Skill {n}:")))));
        self.ask()
    }

    /// The call as a person would read it: the tool's [`Tool::summary`], else name and arguments.
    fn summary_for(&self, name: &str, args: &Value) -> String {
        match self.tools.iter().find(|t| t.name == name) {
            Some(t) => t.summary_of(args),
            None => format!("{name} {args}"),
        }
    }

    /// Gives the model's text. Returns the next step.
    pub fn reply(&mut self, text: &str) -> Step {
        if !matches!(self.phase, Phase::Model) {
            return self.resume();
        }
        match self.read(text) {
            Err(why) => {
                let why = if self.bad >= self.cfg.bad_reply_limit {
                    // The last try failed too: say what the model sent, to help whoever is looking.
                    let snippet: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
                    format!("{why}; its last reply began: {snippet}")
                } else {
                    why
                };
                self.bad_reply(&why)
            }
            Ok(action) => {
                self.bad = 0;
                self.act(action, text)
            }
        }
    }

    /// The person's answer to a [`Step::Plan`].
    pub fn approve_plan(&mut self, yes: bool) -> Step {
        if !matches!(self.phase, Phase::PlanApproval) {
            return self.resume();
        }
        if !yes {
            return self.finish(Stop::Declined, String::new());
        }
        self.approved = true;
        self.calls_before_plan = self.calls;
        if self.cfg.chat {
            self.turns.push(told("The person approved the plan. Carry it out.".into()));
        }
        self.ask()
    }

    /// The output of a [`Step::Run`], with the call's `id`.
    pub fn result(&mut self, id: u32, out: ToolOutput) -> Step {
        let Phase::Tool(call) = self.phase.clone() else {
            return self.resume();
        };
        if call.id != id {
            return self.resume();
        }
        let text = out.for_model();
        let pictures = out.pictures;
        // Each picture's line goes after the result's words.
        let kept = |text: &str| -> Vec<Kept> { pictures.iter().map(|p| Kept { at: text.len(), file: p.clone() }).collect() };
        self.trace.push(Event { kind: "result", text: with_lines(&text, &kept(&text), true) });
        if !self.batch_reply.is_empty() {
            self.batch_done.push((call, text, pictures));
            if !self.queue.is_empty() {
                let next = self.queue.remove(0);
                self.phase = Phase::Tool(next.clone());
                return Step::Run(next);
            }
            // The whole batch has run: one turn for the reply, one for all its results, each call's
            // pictures under its own result.
            let (mut joined, mut pics) = (String::new(), Vec::new());
            for (i, (c, r, shown)) in self.batch_done.drain(..).enumerate() {
                if i > 0 {
                    joined.push_str("\n\n");
                }
                joined.push_str(&format!("{}. {} {}\n{r}", i + 1, c.name, c.args));
                pics.extend(shown.into_iter().map(|file| Kept { at: joined.len(), file }));
            }
            self.turns.push(Turn::Model(std::mem::take(&mut self.batch_reply)));
            self.turns.push(Turn::Result(joined, pics));
            self.keep_newest_pictures();
            return self.ask();
        }
        self.turns.push(Turn::Model(json!({"tool": call.name, "args": call.args}).to_string()));
        let pics = kept(&text);
        self.turns.push(Turn::Result(text, pics));
        self.keep_newest_pictures();
        self.ask()
    }

    /// Drops every picture tool results gave back, leaving the lines that name them: for an app
    /// that changed what a picture may show (a new rule about what must not leave the device), or
    /// that keeps its snapshots small. Later results bring pictures as before.
    pub fn forget_pictures(&mut self) {
        for t in &mut self.turns {
            if let Turn::Result(_, pics) = t {
                for p in pics {
                    p.file.data.clear();
                }
            }
        }
        for (_, _, pics) in &mut self.batch_done {
            for p in pics {
                p.data.clear();
            }
        }
    }

    /// Keeps the data of the newest [`Config::max_pictures`] pictures only: older ones are never
    /// shown again, so they are not carried (nor kept in the snapshot).
    fn keep_newest_pictures(&mut self) {
        let mut left = self.cfg.max_pictures;
        for t in self.turns.iter_mut().rev() {
            if let Turn::Result(_, pics) = t {
                for p in pics.iter_mut().rev().filter(|p| !p.file.data.is_empty()) {
                    if left > 0 {
                        left -= 1;
                    } else {
                        p.file.data.clear();
                    }
                }
            }
        }
    }

    /// The summary the model wrote for a [`Step::Summarize`]. The summarised steps are dropped
    /// from the history and the summary is shown in their place.
    pub fn summary(&mut self, text: &str) -> Step {
        let Phase::Summarize(n) = self.phase else {
            return self.resume();
        };
        let text: String = strip_thinking(text).trim().chars().take(2000).collect();
        if text.is_empty() {
            return self.summary_failed();
        }
        self.trace.push(Event { kind: "summary", text: text.clone() });
        self.turns.drain(..n.min(self.turns.len()));
        self.summary = text;
        self.since_summary = self.turns.len();
        self.ask()
    }

    /// The summary could not be made. The old steps are dropped instead, and the task goes on.
    pub fn summary_failed(&mut self) -> Step {
        let Phase::Summarize(n) = self.phase else {
            return self.resume();
        };
        self.trace.push(Event { kind: "summary", text: "could not be made; the older steps were dropped".into() });
        self.turns.drain(..n.min(self.turns.len()));
        self.since_summary = self.turns.len();
        self.ask()
    }

    /// Your app looked at a finished task and does not accept it (a check failed). Sends the
    /// model back to work with `why` as the latest result. Only works right after [`Step::Done`]
    /// with [`Stop::Done`]; anything else returns the current step unchanged.
    pub fn reject_final(&mut self, why: &str) -> Step {
        let ended_well = matches!(&self.phase, Phase::Done(o) if o.stop == Stop::Done);
        if !ended_well {
            return self.resume();
        }
        self.turns.push(told(why.trim().to_owned()));
        self.trace.push(Event { kind: "check", text: why.trim().to_owned() });
        self.ask()
    }

    /// The model call itself failed (network, key, quota). Ends the task.
    pub fn fail(&mut self, why: &str) -> Step {
        self.finish(Stop::Failed(why.to_owned()), String::new())
    }

    /// Ends the task now, for example when the person presses Stop.
    pub fn stop(&mut self) -> Step {
        self.finish(Stop::Stopped, String::new())
    }

    /// The step the agent is waiting on. Safe to call at any time, and what you call after
    /// [`Agent::restore`]. Calling a method at the wrong time also just returns this.
    pub fn resume(&mut self) -> Step {
        match self.phase.clone() {
            Phase::Idle => self.finish(Stop::Failed("the task was never started".into()), String::new()),
            Phase::Model => Step::Ask(self.request()),
            Phase::Summarize(n) => Step::Summarize(self.summary_request(n)),
            Phase::PlanApproval => Step::Plan(self.plan.clone()),
            Phase::Tool(call) => Step::Run(call),
            Phase::Question(q) => Step::Question(q),
            Phase::Done(o) => Step::Done(o),
        }
    }

    /// The plan the model proposed (empty until it has).
    pub fn plan(&self) -> &[String] {
        &self.plan
    }

    /// The calls of the current batch that come after the one in [`Step::Run`], in order. A host
    /// may start them now, side by side, and give each result with [`Agent::result`] when the
    /// agent asks for it. Empty outside a batch.
    pub fn queued(&self) -> &[ToolCall] {
        &self.queue
    }

    /// How many tool calls have been made.
    pub fn calls(&self) -> u32 {
        self.calls
    }

    /// What has happened so far, in order.
    pub fn trace(&self) -> &[Event] {
        &self.trace
    }

    /// The outcome, once the task is over.
    pub fn outcome(&self) -> Option<&Outcome> {
        match &self.phase {
            Phase::Done(o) => Some(o),
            _ => None,
        }
    }

    // ------------------------------------------------------------ the loop

    fn ask(&mut self) -> Step {
        if self.cfg.summarize {
            if let Some(n) = self.fold_count() {
                self.phase = Phase::Summarize(n);
                return Step::Summarize(self.summary_request(n));
            }
        }
        self.phase = Phase::Model;
        Step::Ask(self.request())
    }

    fn len_of(t: &Turn) -> usize {
        match t {
            Turn::Model(s) | Turn::Person(s) => s.len() + 8,
            Turn::Result(s, pics) => s.len() + 8 + lines_len(pics),
        }
    }

    /// Where the person's latest message is in the history (a conversation only), if it still is.
    fn last_person(&self) -> Option<usize> {
        self.turns.iter().rposition(|t| matches!(t, Turn::Person(_)))
    }

    /// Where the history the model is shown starts: the newest turns that fit in `history_chars`, but
    /// never fewer than two and never starting on a result.
    fn window_start(&self) -> usize {
        let (mut keep, mut size) = (0, 0);
        for t in self.turns.iter().rev() {
            // The length of the line the model reads: its label and the text.
            let len = match t {
                Turn::Model(s) => s.len() + "You: ".len(),
                Turn::Result(s, pics) => s.len() + "Result: ".len() + lines_len(pics),
                Turn::Person(s) => s.len() + "Person: ".len(),
            };
            if size + len > self.cfg.history_chars && keep >= 2 {
                break;
            }
            size += len;
            keep += 1;
        }
        let mut from = self.turns.len() - keep;
        while from > 0 && matches!(self.turns[from], Turn::Result(..)) {
            from -= 1;
        }
        from
    }

    /// Whether the text of a loaded skill is still in the history the model is shown.
    fn skill_in_view(&self, name: &str) -> bool {
        let label = format!("Skill {name}:");
        self.turns.iter().skip(self.window_start()).any(|t| matches!(t, Turn::Result(r, _) if r.starts_with(&label)))
    }

    /// A call that only looks: a tool that reads, when [`Config::look_first`] is on. Handing work
    /// to a specialist is not looking, whatever the tool's own risk.
    fn may_look(&self, name: &str) -> bool {
        self.cfg.look_first && name != DELEGATE && self.visible().any(|t| t.name == name && t.risk == Risk::Read)
    }

    /// Whether the model may make this call now. After the plan is approved, any; before it, only
    /// what [`Config::look_first`] and [`Config::small_edits`] allow. Making something new, reaching
    /// outside the app and handing work to a specialist always wait for the plan.
    fn before_plan(&self, name: &str) -> Result<(), String> {
        if self.approved {
            return Ok(());
        }
        if self.cfg.look_first && (name == USE_SKILL || name == ASK_USER || name == REMEMBER || self.may_look(name)) {
            return Ok(());
        }
        if self.cfg.small_edits > 0 && name != DELEGATE && self.visible().any(|t| t.name == name && t.risk == Risk::Write) {
            return if self.small_used < self.cfg.small_edits {
                Ok(())
            } else {
                Err("that is more than a small change: reply with a plan first, and carry on once the person approves it".into())
            };
        }
        Err("make a plan first".into())
    }

    /// How many of the oldest turns to fold into a summary: when the history is longer than
    /// allowed, everything but the newest turns that fit in half the allowance (at least two,
    /// and the kept part starts on a model turn so a result is never cut from its call).
    fn fold_count(&self) -> Option<usize> {
        let total: usize = self.turns.iter().map(Agent::len_of).sum::<usize>() + self.summary.len();
        // Not again until a few more steps have been taken: older results are still trimmed
        // from the prompt meanwhile, so a summary is worth a call only now and then.
        if total <= self.cfg.history_chars || self.turns.len() < 4 || self.turns.len() < self.since_summary + MIN_TURNS_BETWEEN_SUMMARIES {
            return None;
        }
        let (mut keep, mut size) = (0, 0);
        for t in self.turns.iter().rev() {
            if size + Agent::len_of(t) > self.cfg.history_chars / 2 && keep >= 2 {
                break;
            }
            size += Agent::len_of(t);
            keep += 1;
        }
        let mut from = self.turns.len() - keep;
        while from > 0 && matches!(self.turns[from], Turn::Result(..)) {
            from -= 1;
        }
        (from > 0).then_some(from)
    }

    fn summary_request(&self, n: usize) -> ModelRequest {
        let chat = self.cfg.chat;
        let mut p = if chat { String::from("A conversation with a person.\n") } else { format!("Task: {}\n", self.task) };
        if !self.summary.is_empty() {
            p.push_str(&format!("\nSummary so far:\n{}\n", self.summary));
        }
        p.push_str(if chat { "\nThe next part of the conversation, to fold into the summary:\n" } else { "\nSteps to fold into the summary:\n" });
        for t in self.turns.iter().take(n) {
            match t {
                Turn::Model(m) => p.push_str(&format!("You: {m}\n")),
                Turn::Result(r, pics) => p.push_str(&format!("Result: {}\n", with_lines(r, pics, false))),
                Turn::Person(m) => p.push_str(&format!("Person: {m}\n")),
            }
        }
        p.push_str("\nWrite the new summary now.");
        let system = if chat {
            "You keep notes on a conversation so it can go on later. Write a short factual summary (under 250 words) of what the person asked and decided, the facts and choices they gave (names, numbers, dates), what was done or made (with exact names and cell references), and what is still open. Reply with the summary only."
        } else {
            "You keep notes on a task so work can continue later. Write a short factual summary (under 200 words) of what has been done, what was found, and what is still to do. Keep exact names, numbers, cell references and file names. Reply with the summary only."
        };
        ModelRequest { attachments: Vec::new(), system: system.into(), prompt: p, max_tokens: self.cfg.max_tokens, pictures: Vec::new() }
    }

    fn finish(&mut self, stop: Stop, summary: String) -> Step {
        self.trace.push(Event { kind: "stop", text: stop.label() });
        // A conversation goes on after a task that did not end well: the model is told how it ended.
        if self.cfg.chat && stop != Stop::Done {
            self.turns.push(told(format!("That task ended: {}.", stop.label())));
        }
        let o = Outcome { stop, summary, calls: self.calls, data: std::mem::take(&mut self.final_data) };
        self.phase = Phase::Done(o.clone());
        Step::Done(o)
    }

    fn bad_reply(&mut self, why: &str) -> Step {
        self.bad += 1;
        self.trace.push(Event { kind: "retry", text: why.to_owned() });
        if self.bad > self.cfg.bad_reply_limit {
            return self.finish(Stop::Failed(format!("the model kept giving replies that could not be used ({why})")), String::new());
        }
        self.turns.push(told(format!("Your reply could not be used: {why}. Reply with one JSON object.")));
        self.ask()
    }

    fn act(&mut self, action: Action, raw: &str) -> Step {
        match action {
            Action::Plan(steps) => {
                if !self.cfg.require_plan && self.plan.is_empty() {
                    // Plans are optional here: note it and carry on without asking.
                    self.trace.push(Event { kind: "plan", text: steps.join(" | ") });
                    self.plan = steps;
                    if self.cfg.chat {
                        self.turns.push(Turn::Model(raw.trim().to_owned()));
                        self.turns.push(told("The plan is noted. Carry on.".into()));
                    }
                    return self.ask();
                }
                if self.approved || !self.plan.is_empty() {
                    self.turns.push(Turn::Model(raw.trim().to_owned()));
                    self.turns.push(told("A plan was already approved. Reply with a tool call or the final.".into()));
                    return self.ask();
                }
                if steps.len() > self.cfg.max_plan_steps {
                    return self.bad_reply(&format!("a plan has at most {} steps", self.cfg.max_plan_steps));
                }
                self.trace.push(Event { kind: "plan", text: steps.join(" | ") });
                self.plan = steps.clone();
                if self.cfg.chat {
                    self.turns.push(Turn::Model(raw.trim().to_owned()));
                }
                self.phase = Phase::PlanApproval;
                Step::Plan(steps)
            }
            Action::Tool { name, args } => {
                if let Err(why) = self.before_plan(&name) {
                    return self.bad_reply(&why);
                }
                if name == USE_SKILL {
                    // Read by the agent itself: it does not count against the call limit.
                    let wanted = args["name"].as_str().unwrap_or("").trim().to_lowercase();
                    let reply = match self.skills.iter().find(|s| s.name == wanted) {
                        None => {
                            let names: Vec<&str> = self.skills.iter().map(|s| s.name.as_str()).collect();
                            format!("There is no skill called {wanted}. The skills are {}.", names.join(", "))
                        }
                        // In a conversation the text may have left what the model is shown: then it is given again.
                        Some(_) if self.loaded.contains(&wanted) && (!self.cfg.chat || self.skill_in_view(&wanted)) => format!("The skill {wanted} is already loaded; its instructions are above."),
                        Some(_) if self.loaded.len() >= MAX_SKILLS_LOADED && !self.loaded.contains(&wanted) => format!("Enough skills are loaded ({MAX_SKILLS_LOADED}); carry on with what you have."),
                        Some(s) => {
                            if !self.loaded.contains(&wanted) {
                                self.loaded.push(wanted.clone());
                            }
                            self.trace.push(Event { kind: "skill", text: wanted.clone() });
                            let body: String = s.body.chars().take(MAX_SKILL_GIVEN).collect();
                            format!("Skill {wanted}:\n{body}{}", if s.body.chars().count() > MAX_SKILL_GIVEN { "\n(cut here)" } else { "" })
                        }
                    };
                    self.turns.push(Turn::Model(raw.trim().to_owned()));
                    self.turns.push(told(reply));
                    return self.ask();
                }
                if name == ASK_USER {
                    // Not a call to run, and it does not count against the limit: the person answers.
                    let q = args["question"].as_str().unwrap_or("").trim().to_owned();
                    self.trace.push(Event { kind: "question", text: q.clone() });
                    self.pending_raw = raw.trim().to_owned();
                    self.phase = Phase::Question(q.clone());
                    return Step::Question(q);
                }
                if name == REMEMBER {
                    // Kept by the agent itself: no call to run, and it does not count against the limit.
                    let note = args["note"].as_str().unwrap_or("").to_owned();
                    self.trace.push(Event { kind: "note", text: note.clone() });
                    self.memory.push(note.clone());
                    self.new_notes.push(note);
                    self.turns.push(Turn::Model(raw.trim().to_owned()));
                    self.turns.push(told("Noted. It will be remembered for future tasks.".into()));
                    return self.ask();
                }
                if self.calls >= self.cfg.max_calls {
                    return self.finish(Stop::CallLimit, String::new());
                }
                let tool = self.visible().find(|t| t.name == name).expect("checked when read");
                let (risk, summary) = (tool.risk, tool.summary_of(&args));
                if !self.approved && risk == Risk::Write {
                    // A small edit made before a plan: it counts against what is allowed.
                    self.small_used += 1;
                }
                let call = ToolCall { id: self.next_id, name, args, risk, ask: self.cfg.policy.asks(risk), summary };
                self.next_id += 1;
                self.calls += 1;
                self.trace.push(Event { kind: "call", text: format!("{} {}", call.name, call.args) });
                self.phase = Phase::Tool(call.clone());
                Step::Run(call)
            }
            Action::Batch(calls) => {
                // Before the plan a batch may only look.
                if !self.approved && !calls.iter().all(|(name, _)| self.may_look(name)) {
                    return self.bad_reply("make a plan first");
                }
                if self.calls >= self.cfg.max_calls {
                    return self.finish(Stop::CallLimit, String::new());
                }
                // As many as the call limit still allows; the model sees which ones ran.
                let room = (self.cfg.max_calls - self.calls) as usize;
                let mut made: Vec<ToolCall> = Vec::new();
                for (name, args) in calls.into_iter().take(room) {
                    let tool = self.visible().find(|t| t.name == name).expect("checked when read");
                    let (risk, summary) = (tool.risk, tool.summary_of(&args));
                    let call = ToolCall { id: self.next_id, name, args, risk, ask: self.cfg.policy.asks(risk), summary };
                    self.next_id += 1;
                    self.calls += 1;
                    self.trace.push(Event { kind: "call", text: format!("{} {}", call.name, call.args) });
                    made.push(call);
                }
                self.batch_reply = raw.trim().to_owned();
                let first = made.remove(0);
                self.queue = made;
                self.phase = Phase::Tool(first.clone());
                Step::Run(first)
            }
            Action::Final(summary, data) => {
                // Calls made before the plan (looking, small edits) are not steps of it.
                let made = self.calls - self.calls_before_plan;
                if self.cfg.check_plan_before_final && !self.confirmed && self.approved && (made as usize) + 1 < self.plan.len() {
                    self.confirmed = true;
                    self.trace.push(Event { kind: "check", text: format!("{} calls for a plan of {} steps", made, self.plan.len()) });
                    self.turns.push(Turn::Model(raw.trim().to_owned()));
                    self.turns.push(told(format!(
                        "You said you were done, but only {} tool call{} were made for a plan of {} steps. Compare with the approved plan: do any step not yet done, or reply with the final again if everything is done.",
                        made,
                        if made == 1 { "" } else { "s" },
                        self.plan.len()
                    )));
                    return self.ask();
                }
                self.trace.push(Event { kind: "final", text: summary.clone() });
                if self.cfg.chat {
                    self.turns.push(Turn::Model(raw.trim().to_owned()));
                }
                self.final_data = data;
                self.finish(Stop::Done, summary)
            }
        }
    }

    // ------------------------------------------------------------ reading the model

    fn read(&self, text: &str) -> Result<Action, String> {
        let clean = strip_thinking(text);
        let v = first_action_object(&clean)?;
        if let Some(plan) = v.get("plan") {
            let steps: Vec<String> = plan
                .as_array()
                .ok_or("the plan must be a list of steps")?
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            if steps.is_empty() {
                return Err("a plan needs at least one step".into());
            }
            return Ok(Action::Plan(steps));
        }
        if let Some(f) = v.get("final") {
            return Ok(Action::Final(f.as_str().map(str::to_owned).unwrap_or_else(|| f.to_string()), v.clone()));
        }
        if let Some(list) = v.get("tools") {
            if self.cfg.max_batch <= 1 {
                return Err(r#"one tool call per reply: {"tool":"<name>","args":{...}}"#.into());
            }
            let list = list.as_array().ok_or(r#"tools must be a list of {"tool":"<name>","args":{...}}"#)?;
            if list.is_empty() {
                return Err("tools is empty; name at least one call".into());
            }
            if list.len() > self.cfg.max_batch {
                return Err(format!("at most {} calls at once", self.cfg.max_batch));
            }
            let mut calls = Vec::new();
            for item in list {
                let (name, args) = self.read_call(item)?;
                if [REMEMBER, USE_SKILL, ASK_USER].contains(&name.as_str()) {
                    return Err(format!("{name} goes in a reply of its own, not in a list of calls"));
                }
                calls.push((name, args));
            }
            return Ok(if calls.len() == 1 {
                let (name, args) = calls.remove(0);
                Action::Tool { name, args }
            } else {
                Action::Batch(calls)
            });
        }
        let (name, args) = self.read_call(&v)?;
        Ok(Action::Tool { name, args })
    }

    /// One `{"tool": .., "args": {..}}` object: the tool must exist and the arguments must pass.
    fn read_call(&self, v: &Value) -> Result<(String, Value), String> {
        // Where the tool's name is. Models don't always say "tool": some write "name" (or
        // "tool_name", "function", "action"), some write {"<tool>": {..args..}}. Those are
        // taken only when the value really is one of the tools, so an argument that happens
        // to be called "name" is never mistaken for one.
        let is_tool = |n: &str| self.visible().any(|t| t.name == n);
        let (name, key, wrapped): (&str, &str, Option<&Value>) = if let Some(n) = v.get("tool").and_then(Value::as_str) {
            (n, "tool", None)
        } else if let Some((k, n)) = ["name", "tool_name", "function", "action"]
            .iter()
            .find_map(|k| v.get(*k).and_then(Value::as_str).filter(|n| is_tool(n)).map(|n| (*k, n)))
        {
            (n, k, None)
        } else if let Some((n, inner)) = v.as_object().and_then(|o| o.iter().find(|(k, val)| val.is_object() && is_tool(k))) {
            (n.as_str(), n.as_str(), Some(inner))
        } else if let Some(n) = self.tool_named_by_args(v) {
            // No name anywhere, only arguments: the one tool they fit.
            (n, "", None)
        } else {
            return Err(r#"the reply named no tool, plan or final. Reply with exactly one of {"plan":["step", ...]}, {"tool":"<name>","args":{...}} or {"final":"what was done"}"#.into());
        };
        let tool = self.visible().find(|t| t.name == name).ok_or_else(|| {
            let names: Vec<&str> = self.visible().map(|t| t.name.as_str()).collect();
            format!("there is no tool called {name}; the tools are {}", names.join(", "))
        })?;
        // Some models put the arguments next to the tool name instead of inside `args`, or split
        // them between the two: take both, with `args` winning.
        let mut given = serde_json::Map::new();
        if let Some(Value::Object(inner)) = wrapped {
            for (k, val) in inner {
                given.insert(k.clone(), val.clone());
            }
        } else if let Value::Object(o) = v {
            for (k, val) in o {
                if k != key && k != "args" {
                    given.insert(k.clone(), val.clone());
                }
            }
        }
        if let Some(Value::Object(a)) = v.get("args").or_else(|| wrapped.and_then(|w| w.get("args"))) {
            for (k, val) in a {
                given.insert(k.clone(), val.clone());
            }
        }
        given.remove("args");
        let args = tool.check(&Value::Object(given))?;
        Ok((name.to_owned(), args))
    }

    /// For a reply that gives arguments but no tool name (`{"args":{"query":"x","limit":8}}`):
    /// the single visible tool whose required arguments are all present and which declares
    /// every argument given. Two tools fitting, or none, is no match, so a guess is never
    /// made between tools.
    fn tool_named_by_args(&self, v: &Value) -> Option<&str> {
        let given: Vec<&str> = match v.get("args") {
            Some(Value::Object(a)) if !a.is_empty() => a.keys().map(String::as_str).collect(),
            _ => return None,
        };
        let mut fits = self.visible().filter(|t| {
            t.name != DELEGATE
                && t.name != REMEMBER
                && t.name != USE_SKILL
                && t.args.iter().filter(|a| a.required).all(|a| given.contains(&a.name.as_str()))
                && given.iter().all(|g| t.args.iter().any(|a| a.name == *g))
        });
        let first = fits.next()?;
        fits.next().is_none().then_some(first.name.as_str())
    }

    // ------------------------------------------------------------ what the model is told

    fn request(&self) -> ModelRequest {
        let (prompt, pictures) = self.prompt();
        ModelRequest { system: self.system(), prompt, max_tokens: self.cfg.max_tokens, attachments: self.attachments.clone(), pictures }
    }

    fn system(&self) -> String {
        let mut s = String::new();
        if !self.cfg.instructions.trim().is_empty() {
            s.push_str(self.cfg.instructions.trim());
            s.push_str("\n\n");
        }
        if self.cfg.chat {
            s.push_str("You talk with a person and do what they ask, one step at a time. The conversation so far is below; what the person said last is what to answer now. Reply with exactly one JSON object and nothing else: no code fences, no explanation.\n");
        } else {
            s.push_str("You carry out a task one step at a time. Reply with exactly one JSON object and nothing else: no code fences, no explanation.\n");
        }
        if self.cfg.require_plan && (self.cfg.look_first || self.cfg.small_edits > 0) {
            // What may come before the plan, in words.
            let mut free: Vec<String> = Vec::new();
            if self.cfg.look_first {
                free.push("look with the read-only tools below".into());
                if !self.skills.is_empty() {
                    free.push("load skills".into());
                }
                if self.questions_on {
                    free.push("ask the person questions".into());
                }
            }
            if self.cfg.small_edits > 0 {
                free.push(format!("make up to {} small changes that need no plan", self.cfg.small_edits));
            }
            let list = match free.as_slice() {
                [only] => only.clone(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
                [] => String::new(),
            };
            s.push_str(&format!(
                "Until the plan is approved you may {list}. Anything else needs a plan first: reply {{\"plan\":[\"short step\", ...]}} with at most {} steps; it is carried out once the person approves it.\nEach reply is one tool call, a plan or the end:\n",
                self.cfg.max_plan_steps
            ));
        } else if self.cfg.require_plan {
            s.push_str(&format!("First reply: {{\"plan\":[\"short step\", ...]}} with at most {} steps.\nAfter the plan is approved, each reply is one tool call or the end:\n", self.cfg.max_plan_steps));
        } else {
            s.push_str("Each reply is a plan, one tool call, or the end:\n  {\"plan\":[\"short step\", ...]}\n");
        }
        for t in self.visible() {
            s.push_str(&t.describe());
            s.push('\n');
        }
        if self.cfg.max_batch > 1 {
            s.push_str(&format!(
                "  {{\"tools\":[{{\"tool\":\"<name>\",\"args\":{{...}}}}, ...]}}  up to {} calls at once, only for calls that do not need each other's results\n",
                self.cfg.max_batch
            ));
        }
        s.push_str(if self.cfg.chat {
            "  {\"final\":\"your reply to the person: an answer, your questions, or what was done\"}\n"
        } else {
            "  {\"final\":\"one or two sentences on what was done\"}\n"
        });
        if !self.skills.is_empty() {
            s.push_str("Skills you can load with use_skill:\n");
            for k in &self.skills {
                s.push_str(&format!("  - {}: {}\n", k.name, k.description.chars().take(400).collect::<String>()));
            }
        }
        s.push_str("Look before you change anything. A change may be held for the person to approve; the next message tells you what happened. If a call fails, fix it or finish and say so.");
        s
    }

    /// The prompt, and the pictures in it with their places.
    fn prompt(&self) -> (String, Vec<Placed>) {
        // A conversation has no single task: its transcript, which ends with what the person said last, says it.
        let chat = self.cfg.chat;
        let mut s = if chat { String::new() } else { format!("Task: {}\n", self.task) };
        if !self.context.is_empty() {
            if !chat {
                s.push('\n');
            }
            s.push_str(&self.context);
            s.push('\n');
        }
        if !self.memory.is_empty() {
            s.push_str("\nRemembered from before (use it where it matters):\n");
            let from = self.memory.len().saturating_sub(MAX_NOTES_SHOWN);
            for n in &self.memory[from..] {
                s.push_str(&format!("- {}\n", n.chars().take(MAX_NOTE_CHARS).collect::<String>()));
            }
        }
        if self.approved && !self.plan.is_empty() {
            s.push_str("\nApproved plan:\n");
            for (i, p) in self.plan.iter().enumerate() {
                s.push_str(&format!("{}. {p}\n", i + 1));
            }
        }
        if !self.summary.is_empty() {
            s.push_str(&format!("\nSummary of the earlier {}:\n{}\n", if chat { "conversation" } else { "steps" }, self.summary));
        }
        let from = self.window_start();
        if from > 0 {
            s.push_str(if chat { "\n(earlier part of the conversation left out)\n" } else { "\n(earlier steps left out)\n" });
        }
        // What the person said last is always in front of the model, however many steps came after it.
        if chat && self.last_person().is_none_or(|p| p < from) {
            s.push_str(&format!("\nThe person's latest message, from before the steps below: {}\n", self.task));
        }
        // The pictures shown: the newest in view, up to the limit (a snapshot may hold more).
        let mut left = self.cfg.max_pictures;
        let mut shown: Vec<(usize, usize)> = Vec::new();
        for (ti, t) in self.turns.iter().enumerate().skip(from).rev() {
            if let Turn::Result(_, pics) = t {
                for (pi, _) in pics.iter().enumerate().rev().filter(|(_, p)| !p.file.data.is_empty()) {
                    if left > 0 {
                        left -= 1;
                        shown.push((ti, pi));
                    }
                }
            }
        }
        let mut placed = Vec::new();
        if from < self.turns.len() {
            s.push('\n');
            for (ti, t) in self.turns.iter().enumerate().skip(from) {
                if ti > from {
                    s.push('\n');
                }
                match t {
                    Turn::Model(m) => s.push_str(&format!("You: {m}")),
                    Turn::Person(m) => s.push_str(&format!("Person: {m}")),
                    Turn::Result(r, pics) => {
                        s.push_str("Result: ");
                        let mut at = 0;
                        for (pi, p) in pics.iter().enumerate() {
                            let to = place(r, p.at, at);
                            s.push_str(&r[at..to]);
                            at = to;
                            let on = shown.contains(&(ti, pi));
                            s.push_str(&picture_line(&p.file.name, on));
                            if on {
                                placed.push(Placed { at: s.len(), picture: p.file.clone() });
                            }
                        }
                        s.push_str(&r[at..]);
                    }
                }
            }
            s.push('\n');
        }
        s.push_str(if self.cfg.require_plan && !self.approved {
            if self.cfg.look_first || self.cfg.small_edits > 0 {
                "\nReply with a tool call, the plan, or the final."
            } else {
                "\nReply with the plan."
            }
        } else {
            "\nReply with the next tool call, or the final."
        });
        (s, placed)
    }

    // ------------------------------------------------------------ snapshot

    /// The whole state as JSON text. Keep it anywhere (a file, a database row); after a restart
    /// give it to [`Agent::restore`] and call [`Agent::resume`].
    pub fn snapshot(&self) -> String {
        self.snapshot_with(true)
    }

    /// [`Agent::snapshot`] without the data of the pictures tool results gave back, only the lines
    /// that name them: for an app that keeps its snapshots small, or that must not store what a
    /// picture shows. Restored from it, an agent shows those pictures as no longer shown.
    pub fn snapshot_without_pictures(&self) -> String {
        self.snapshot_with(false)
    }

    fn snapshot_with(&self, pictures: bool) -> String {
        let data = |d: &str| if pictures { d.to_owned() } else { String::new() };
        let turns: Vec<Value> = self
            .turns
            .iter()
            .map(|t| match t {
                Turn::Model(m) => json!(["m", m]),
                // A picture as [place, name, type, data]; its data is empty once it is no longer shown.
                Turn::Result(r, pics) if pics.is_empty() => json!(["r", r]),
                Turn::Result(r, pics) => json!(["r", r, pics.iter().map(|p| json!([p.at, p.file.name, p.file.mime, data(&p.file.data)])).collect::<Vec<_>>()]),
                Turn::Person(p) => json!(["p", p]),
            })
            .collect();
        let (phase, call, outcome) = match &self.phase {
            Phase::Idle => ("idle", Value::Null, Value::Null),
            Phase::Model => ("model", Value::Null, Value::Null),
            Phase::Summarize(n) => ("summarize", json!(n), Value::Null),
            Phase::PlanApproval => ("plan", Value::Null, Value::Null),
            Phase::Tool(c) => ("tool", json!({"id": c.id, "name": c.name, "args": c.args}), Value::Null),
            Phase::Question(q) => ("question", json!(q), Value::Null),
            Phase::Done(o) => ("done", Value::Null, json!({"stop": o.stop.label(), "failed": matches!(o.stop, Stop::Failed(_)), "summary": o.summary, "data": o.data})),
        };
        json!({
            "v": 1, "task": self.task, "context": self.context, "plan": self.plan,
            "approved": self.approved, "confirmed": self.confirmed, "calls": self.calls,
            "calls_before_plan": self.calls_before_plan, "small_used": self.small_used,
            "next_id": self.next_id, "bad": self.bad, "turns": turns, "summary": self.summary, "memory": self.memory, "new_notes": self.new_notes, "memory_on": self.memory_on, "since": self.since_summary, "loaded": self.loaded,
            "batch_reply": self.batch_reply,
            "questions_on": self.questions_on, "pending_raw": self.pending_raw,
            "attachments": self.attachments.iter().map(|x| json!([x.name, x.mime, x.data])).collect::<Vec<_>>(),
            "queue": self.queue.iter().map(|c| json!({"id": c.id, "name": c.name, "args": c.args})).collect::<Vec<_>>(),
            "batch_done": self.batch_done.iter().map(|(c, r, pics)| json!({"id": c.id, "name": c.name, "args": c.args, "result": r, "pictures": pics.iter().map(|x| json!([x.name, x.mime, data(&x.data)])).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "phase": phase, "call": call, "outcome": outcome,
        })
        .to_string()
    }

    /// Rebuilds an agent from [`Agent::snapshot`] text. Give it the same tools (and a config).
    /// A task that had ended comes back ended.
    pub fn restore(cfg: Config, tools: Vec<Tool>, snapshot: &str) -> Result<Agent, String> {
        let v: Value = serde_json::from_str(snapshot).map_err(|_| "the snapshot is not JSON".to_string())?;
        if v["v"] != 1 {
            return Err("the snapshot is from another version".into());
        }
        let text = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        let mut a = Agent::new(cfg, tools);
        a.task = text("task");
        a.context = text("context");
        a.plan = v["plan"].as_array().map(|p| p.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        a.approved = v["approved"].as_bool().unwrap_or(false);
        a.confirmed = v["confirmed"].as_bool().unwrap_or(false);
        a.calls = v["calls"].as_u64().unwrap_or(0) as u32;
        a.calls_before_plan = v["calls_before_plan"].as_u64().unwrap_or(0) as u32;
        a.small_used = v["small_used"].as_u64().unwrap_or(0) as u32;
        a.next_id = v["next_id"].as_u64().unwrap_or(1) as u32;
        a.bad = v["bad"].as_u64().unwrap_or(0) as u32;
        a.summary = text("summary");
        let notes = |k: &str| -> Vec<String> { v[k].as_array().map(|n| n.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
        a.memory = notes("memory");
        a.new_notes = notes("new_notes");
        a.since_summary = v["since"].as_u64().unwrap_or(0) as usize;
        a.loaded = v["loaded"].as_array().map(|n| n.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        if v["memory_on"].as_bool().unwrap_or(false) {
            a.add_remember_tool();
        }
        a.batch_reply = text("batch_reply");
        a.pending_raw = text("pending_raw");
        if v["questions_on"].as_bool().unwrap_or(false) {
            a.add_question_tool();
        }
        let file_of = |name: &Value, mime: &Value, data: &Value| Attachment {
            name: name.as_str().unwrap_or("").to_owned(),
            mime: mime.as_str().unwrap_or("").to_owned(),
            data: data.as_str().unwrap_or("").to_owned(),
        };
        for x in v["attachments"].as_array().into_iter().flatten() {
            a.attachments.push(file_of(&x[0], &x[1], &x[2]));
        }
        let call_of = |c: &Value, a: &Agent| -> Result<ToolCall, String> {
            let name = c["name"].as_str().unwrap_or("");
            let risk = a.tools.iter().find(|t| t.name == name).ok_or_else(|| format!("the snapshot needs the tool {name}, which is not registered"))?.risk;
            Ok(ToolCall { id: c["id"].as_u64().unwrap_or(0) as u32, name: name.to_owned(), args: c["args"].clone(), risk, ask: a.cfg.policy.asks(risk), summary: a.summary_for(name, &c["args"]) })
        };
        for c in v["queue"].as_array().into_iter().flatten() {
            let call = call_of(c, &a)?;
            a.queue.push(call);
        }
        for c in v["batch_done"].as_array().into_iter().flatten() {
            let call = call_of(c, &a)?;
            let pics = c["pictures"].as_array().into_iter().flatten().map(|x| file_of(&x[0], &x[1], &x[2])).collect();
            a.batch_done.push((call, c["result"].as_str().unwrap_or("").to_owned(), pics));
        }
        for t in v["turns"].as_array().into_iter().flatten() {
            let body = t[1].as_str().unwrap_or("").to_owned();
            a.turns.push(match t[0].as_str() {
                Some("m") => Turn::Model(body),
                Some("p") => Turn::Person(body),
                _ => Turn::Result(
                    body,
                    t[2].as_array().into_iter().flatten().map(|p| Kept { at: p[0].as_u64().unwrap_or(0) as usize, file: file_of(&p[1], &p[2], &p[3]) }).collect(),
                ),
            });
        }
        a.phase = match v["phase"].as_str().unwrap_or("") {
            "model" => Phase::Model,
            "summarize" => Phase::Summarize(v["call"].as_u64().unwrap_or(0) as usize),
            "plan" => Phase::PlanApproval,
            "tool" => {
                let name = v["call"]["name"].as_str().unwrap_or("");
                // A delegation is not a registered tool until specialists are given again.
                let risk = if name == DELEGATE {
                    Risk::Read
                } else {
                    a.tools.iter().find(|t| t.name == name).ok_or_else(|| format!("the snapshot needs the tool {name}, which is not registered"))?.risk
                };
                Phase::Tool(ToolCall {
                    id: v["call"]["id"].as_u64().unwrap_or(0) as u32,
                    name: name.to_owned(),
                    args: v["call"]["args"].clone(),
                    risk,
                    ask: a.cfg.policy.asks(risk),
                    summary: a.summary_for(name, &v["call"]["args"]),
                })
            }
            "question" => Phase::Question(v["call"].as_str().unwrap_or("").to_owned()),
            "done" => {
                let label = v["outcome"]["stop"].as_str().unwrap_or("done").to_owned();
                let stop = if v["outcome"]["failed"].as_bool().unwrap_or(false) {
                    Stop::Failed(label.trim_start_matches("stopped: ").to_owned())
                } else {
                    match label.as_str() {
                        "stopped at the call limit" => Stop::CallLimit,
                        "plan not approved" => Stop::Declined,
                        "stopped" => Stop::Stopped,
                        _ => Stop::Done,
                    }
                };
                Phase::Done(Outcome { stop, summary: v["outcome"]["summary"].as_str().unwrap_or("").to_owned(), calls: a.calls, data: v["outcome"]["data"].clone() })
            }
            _ => Phase::Idle,
        };
        Ok(a)
    }
}

/// The first JSON object in the text that looks like an answer (it has `plan`, `tool` or
/// `final`), even when the model wrote words around it or a second object after it. Falls back
/// to the first object that parses at all.
fn first_action_object(text: &str) -> Result<Value, String> {
    let bytes = text.as_bytes();
    let mut first_ok: Option<Value> = None;
    let mut cut = false;
    let mut from = 0;
    while let Some(off) = text[from..].find('{') {
        let start = from + off;
        // Find the matching close, skipping braces inside strings.
        let (mut depth, mut in_str, mut esc, mut end) = (0usize, false, false, None);
        for (i, &b) in bytes.iter().enumerate().skip(start) {
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        match end {
            Some(e) => {
                if let Ok(v) = serde_json::from_str::<Value>(&text[start..=e]) {
                    if v.get("plan").is_some() || v.get("tool").is_some() || v.get("tools").is_some() || v.get("final").is_some() {
                        return Ok(v);
                    }
                    first_ok.get_or_insert(v);
                }
                from = start + 1;
            }
            None => {
                cut = true;
                break;
            }
        }
    }
    first_ok.ok_or_else(|| {
        if cut {
            "the reply was cut off before its JSON object ended, so it was too long. Write less in one call (for example fewer or shorter blocks) and make another call for the rest".to_string()
        } else if text.contains('{') {
            "the reply was not valid JSON".to_string()
        } else {
            "the reply had no JSON object in it".to_string()
        }
    })
}

/// Removes the thinking some models put in front of an answer (`<think>...</think>`).
fn strip_thinking(text: &str) -> String {
    let mut out = text.to_owned();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out
}
