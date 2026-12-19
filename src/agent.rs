//! The loop. It never calls a model and never runs a tool: it tells you what to do next
//! ([`Step`]) and you tell it what happened. That is the whole contract.

use serde_json::{json, Value};

use crate::extension::{Context, Extension, Proposed};
use crate::gate::{self, Answer, Effect, Ended, Grant, Judged, Judgement, Level, Marks, Rules, Sends, Verdict};
use crate::marks::{addresses_in, Seen};
use std::sync::Arc;

use crate::model::{Block, Call, Job, Message, Reply, Role, Span, Usage};
use crate::history::{estimate_tokens, too_long, Chunks, History};
use crate::protocol::{calls_json, Form, Move, Protocol, TextProtocol};
use std::borrow::Cow;

mod team;
use team::Crowd;
pub use team::{Ready, Team};

/// What one picture counts for in tokens, when deciding cuts.
const PICTURE_TOKENS: usize = 1000;
/// The least room a history keeps after the model said a request was too long.
const MIN_ROOM_TOKENS: usize = 500;
const MIN_ROOM_CHARS: usize = 2000;

/// Where to cut a result so its size (by `size`) is at most `limit`, on a character boundary; `None`
/// when it fits.
fn clip_at(text: &str, limit: usize, size: impl Fn(&str) -> usize) -> Option<usize> {
    if size(text) <= limit {
        return None;
    }
    // The longest start that fits, found by halving.
    let (mut lo, mut hi) = (0usize, text.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut at = mid;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        if at > lo && size(&text[..at]) <= limit {
            lo = at;
        } else {
            hi = mid - 1;
        }
    }
    Some(lo)
}

/// A result cut at `at`, saying how much was left out.
fn clipped(text: &str, at: Option<usize>) -> Cow<'_, str> {
    match at {
        None => Cow::Borrowed(text),
        Some(at) => Cow::Owned(format!("{}\n(cut here: the other {} characters were left out so the request fits the model)", &text[..at], text[at..].chars().count())),
    }
}
use crate::types::Reopen;
use crate::plan::PlanPlace;
use crate::veil::Veil;
use crate::tool_search::{find_tool, FIND_TOOL};
use crate::reply_check::{CheckedStream, ReplyCheck};
use crate::recipe::Specialist;
use crate::types::{AgentError, AgentId, Approval, HandOver, Input, Inspect};
use crate::skill::Skill;
use crate::tool::{Kind, Policy, Risk, Tool, ToolCall, ToolOutput};

/// The name of the tool that hands work to a specialist. Reserved.
pub const DELEGATE: &str = "delegate";
/// The name of the tool that makes a helper (only with [`Team::helpers`]). Reserved. The agent
/// runs the helper itself, beside the lead.
pub const HELPER: &str = "helper";

/// The name of the tool that keeps a note for later tasks. Reserved. The agent handles it
/// itself: nothing for your app to run, only [`Agent::new_notes`] to store.
pub const REMEMBER: &str = "remember";

/// The fewest turns (a call and its result are two) added between one summary and the next.
const MIN_TURNS_BETWEEN_SUMMARIES: usize = 6;

/// The name of the tool that loads a skill. Reserved. The agent handles it itself.
pub const USE_SKILL: &str = "use_skill";
/// The agent's own tools, which it answers or runs itself.
const KERNEL_TOOLS: [&str; 6] = [DELEGATE, HELPER, REMEMBER, USE_SKILL, ASK_USER, FIND_TOOL];

/// Whether a tool name is the agent's own, so no host tool may have it.
pub(crate) fn reserved(name: &str) -> bool {
    KERNEL_TOOLS.contains(&name)
}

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
    /// where they were. 4 by default; pictures cost a model far more than words. With
    /// [`Config::messages`] the older ones are dropped only when twice as many are carried, several at
    /// a time, so the cached beginning changes seldom.
    pub max_pictures: usize,
    /// Also give the request as real messages ([`ModelRequest::messages`]), built for caching:
    /// what changes least comes first, and the conversation only grows at the end. `system` and
    /// `prompt` stay exactly as they were. Off by default.
    pub messages: bool,
    /// The model's context window in tokens, when known: the messages' history may use what the
    /// instructions, the task and the reply leave of it. `0` (the default): a third of
    /// `history_chars`, counted as tokens.
    pub context_tokens: u32,
    /// The most tokens one task may use, as the provider reports them with each reply
    /// ([`crate::Reply::usage`]): in and out together. `0` (the default): no limit.
    pub token_limit: u64,
    /// The most money one task may cost, by `price`. `0.0` (the default): no limit.
    pub cost_limit: f64,
    /// What tokens cost, for `cost_limit` and [`Agent::spent`].
    pub price: Price,
    /// Keep a last reply in reserve: at a limit (calls, tokens or money) the model is asked once
    /// more, with no tools, for what it has, so the task still ends with an answer; and near a
    /// limit it is told to finish. Off by default: at the call limit the task ends at once.
    pub reserve: bool,
    /// How many times a request is asked again when the model call fails
    /// ([`Agent::model_failed`]), each time with [`ModelRequest::attempt`] one higher, so the host
    /// can use another model. `0` (the default): a failure ends the task, as before.
    pub retries: u32,
}

/// What tokens cost, per million.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Price {
    pub input: f64,
    /// Input tokens read from the provider's cache.
    pub cached: f64,
    pub output: f64,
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
            messages: false,
            context_tokens: 0,
            token_limit: 0,
            cost_limit: 0.0,
            price: Price::default(),
            reserve: false,
            retries: 0,
        }
    }
}

/// What to send to the model. Send `system` and `prompt` as a system message and a user
/// message (or however your model takes them), then give its text to [`Agent::reply`]. With
/// [`Config::messages`], send `messages` instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    /// The same request as real messages, only with [`Config::messages`]: the instructions as a
    /// system message, then the task, then the conversation. Each turn the list only grows at the
    /// end, except at a planned cut. Pictures and files are in place. Empty otherwise.
    pub messages: Vec<Message>,
    /// How many of the first `messages` stay the same for the whole task (the instructions and
    /// the task): where to mark the end of the stable part for a provider that must be told.
    pub stable: usize,
    /// The tools for a provider's native tool calls, one JSON object each: `name`, `description`
    /// and `parameters` (a JSON Schema). Empty unless the agent's protocol uses native calls
    /// ([`Agent::with_protocol`]); then the instructions do not list the tools.
    pub tools: Vec<Value>,
    /// How many planned cuts the messages have had in this task. Between two requests with the
    /// same number, the second's messages begin with all of the first's.
    pub cuts: u32,
    /// What the request is for, so the host may pick a cheaper model for some.
    pub job: Job,
    /// `0` the first time; then how many times this request is asked again after the model call
    /// failed ([`Config::retries`]). From `1` on, a host may send it to another model.
    pub attempt: u32,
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

/// What to do next. More kinds may come in later versions, so a `match` on it ends with
/// `_ => agent.unsupported()`, which never runs an action and never means yes.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[allow(clippy::large_enum_variant)]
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
    /// Only with extensions: look at the thing a call is for, as it is now, and give the facts
    /// with [`Agent::facts`].
    Inspect(Inspect),
    /// Only with extensions: show this to the person and give their answer with [`Agent::decide`].
    /// The real call comes as a [`Step::Run`] only after a yes.
    Approve(Approval),
    /// Only with extensions: this part is the person's to do, such as typing a card number. Let
    /// them, then call [`Agent::handed`].
    HandOver(HandOver),
    /// Only after [`Agent::open`]: this call had been handed to the host when the task was saved,
    /// so it may have happened. Find out, then give its result, or call [`Agent::settle`]. It is
    /// never run a second time by itself.
    Check(ToolCall),
}

/// Why a task ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The model finished.
    Done,
    /// It used all its calls.
    CallLimit,
    /// It used all the tokens or money it may (`token` or `cost`): see [`Config::token_limit`].
    Limit(String),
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
            Stop::Limit(what) => format!("stopped at the {what} limit"),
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
    /// A call that was under way when the task was stopped: it may have happened. Show it, and
    /// call [`Agent::settle`] when you learn what became of it.
    pub unsettled: Option<ToolCall>,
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
    /// The model's reply as the old prompt shows it, and its native calls if it made them so.
    Model(String, Option<Box<Native>>),
    /// A result, or anything else the model is told, with the pictures a tool gave back.
    Result(String, Vec<Kept>),
    /// What the person said (only with [`Config::chat`]).
    Person(String),
    /// Something only the messages show, never the old prompt: the approved plan, what is open
    /// in the app when the person speaks. Only with [`Config::messages`].
    Aside(String),
}

/// A reply with native tool calls: its words, its calls with their ids, and the provider's own
/// message, kept to be sent back as it came.
#[derive(Clone, Debug, PartialEq)]
struct Native {
    text: String,
    calls: Vec<Call>,
    raw: Value,
    from: String,
}

impl Native {
    fn to_json(&self) -> Value {
        json!({"text": self.text, "calls": self.calls.iter().map(|c| json!([c.id, c.name, c.args])).collect::<Vec<_>>(), "raw": self.raw, "from": self.from})
    }

    fn from_json(v: &Value) -> Option<Native> {
        let calls = v["calls"].as_array()?.iter().map(|c| Call { id: c[0].as_str().unwrap_or("").to_owned(), name: c[1].as_str().unwrap_or("").to_owned(), args: c[2].clone() }).collect();
        Some(Native { text: v["text"].as_str().unwrap_or("").to_owned(), calls, raw: v["raw"].clone(), from: v["from"].as_str().unwrap_or("").to_owned() })
    }
}

/// The state of the messages: where their history starts, and the note that stands for what
/// was cut. It changes only at a cut, so the beginning stays the same between cuts.
#[derive(Clone, Debug, Default)]
struct Talk {
    /// The native calls of the reply being carried out, until its turn goes into the history.
    native: Option<Native>,
    /// How many call ids the agent has made, for calls a provider gave none.
    ids: u32,
    /// How many planned cuts there have been: each one may change the beginning.
    cuts: u32,
    /// The model said the latest request was too long, and it was asked again with less.
    shrunk: bool,
    /// What this task has used, and what it cost.
    spent: Usage,
    cost: f64,
    /// The model was told it is near a limit.
    warned: bool,
    /// The reply kept in reserve is being asked for: the limit that was reached.
    last: Option<Stop>,
    /// How many times the current request was asked again after the model call failed.
    attempt: u32,
    /// This agent is a specialist the lead handed work to.
    helper: bool,
    /// What the person said while the agent worked, until the next request.
    news: Vec<String>,
    /// After that: how much of the history the old prompt (in characters) and the messages (in
    /// tokens) may use from now on.
    room_chars: Option<usize>,
    room_tokens: Option<usize>,
    /// The first turn the messages show.
    from: usize,
    /// What stands for the turns before `from`: the summary, the plan and the person's latest
    /// words when they were cut. Fixed at the cut.
    cut_note: String,
}

/// A picture kept with a result: where its line goes in the result's text, and the picture. Its
/// data is emptied once it is no longer shown (older than the newest [`Config::max_pictures`]).
#[derive(Clone, Debug)]
struct Kept {
    at: usize,
    file: Attachment,
    /// From an extension's call, such as a picture of the screen: never in a snapshot.
    ext: bool,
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
    Inspect(Inspect),
    Approve(Approval),
    HandOver(HandOver),
    Check(ToolCall),
    /// The lead waits for the agents working side by side ([`Team`]); their steps are the ready ones.
    Waiting,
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
    /// The permissions the open plan's places would give, if the person allows them with it.
    plan_grants: Vec<Grant>,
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
    /// Extensions, which of them owns each of their tools, and their fixed text for the model.
    exts: Vec<Box<dyn Extension>>,
    ext_tools: Vec<(String, usize)>,
    guidance: Vec<String>,
    rules: Rules,
    /// Permissions: those passed in (always), and those the person gave in this task.
    grants: Vec<Grant>,
    /// What has been read so far, and every address met.
    marks: Marks,
    seen: Seen,
    /// Each call handed over to the host or the person: its extension, tool, place and number.
    handed: Vec<(String, String, String, u32)>,
    /// The extension's call in progress, from the request to its result.
    open: Option<Open>,
    /// With extensions, the calls of a batch not yet started, and whether the rest must wait.
    rest: Vec<(String, Value)>,
    batch_stop: bool,
    /// The call that was under way when the task was stopped, until the host settles it.
    unsettled: Option<ToolCall>,
    /// Goes up with every step, so a host can tell an old snapshot from a new one.
    revision: u64,
    /// Yeses kept for one use after a restore: the extension, the tool and what was approved.
    kept: Vec<(String, String, Judgement)>,
    /// The saved state of extensions the host left out on purpose, written back unchanged.
    ext_saved: Vec<(String, Value)>,
    /// Which agent this is: 0 for the lead, then each specialist in turn.
    id: AgentId,
    /// With extensions, the specialist at work: it has the extensions, permissions and marks
    /// until it is done, and every answer goes to it.
    child: Option<Box<Agent>>,
    child_name: String,
    next_agent: u32,
    /// The messages' own state (only with [`Config::messages`]).
    talk: Talk,
    /// How tools are shown and replies read.
    protocol: Arc<dyn Protocol>,
    /// What is kept and cut of the messages' history.
    history: Arc<dyn History>,
    /// The trace as data.
    spans: Vec<Span>,
    /// Agents working side by side, when the host allows it ([`Agent::with_team`]).
    crowd: Crowd,
    /// Private details hidden from the model ([`Agent::with_veil`]). Not in a snapshot.
    veil: Option<Arc<Veil>>,
    /// With many tools ([`Agent::with_tool_search`]): past how many only some are shown, the ones
    /// always shown, and the ones the model found.
    search: Option<(usize, Vec<String>)>,
    found: Vec<String>,
    /// The size limit of the history kept ([`Agent::with_size_limit`]), the old steps handed off
    /// and not yet taken, and how many turns were handed off in all.
    size_limit: Option<usize>,
    old: Vec<String>,
    old_count: usize,
}

/// An extension's call in progress.
#[derive(Clone, Debug)]
struct Open {
    call: u32,
    /// The extension, or `None` for the kernel's own (`remember`).
    ext: Option<usize>,
    tool: String,
    args: Value,
    judged: Option<Judged>,
    /// What the person said yes to, if they did.
    approved: Option<Judgement>,
    changes: u32,
    /// It came back from a snapshot: the page it was judged on is probably gone.
    restored: bool,
}

enum Action {
    Plan(Vec<String>, Vec<PlanPlace>),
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
            plan_grants: Vec::new(),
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
            exts: Vec::new(),
            ext_tools: Vec::new(),
            guidance: Vec::new(),
            rules: Rules::default(),
            grants: Vec::new(),
            marks: Marks::none(),
            seen: Seen::default(),
            handed: Vec::new(),
            open: None,
            rest: Vec::new(),
            batch_stop: false,
            unsettled: None,
            revision: 0,
            kept: Vec::new(),
            ext_saved: Vec::new(),
            id: AgentId(0),
            child: None,
            child_name: String::new(),
            next_agent: 1,
            talk: Talk::default(),
            protocol: Arc::new(TextProtocol),
            history: Arc::new(Chunks::default()),
            spans: Vec::new(),
            crowd: Crowd::default(),
            veil: None,
            search: None,
            found: Vec::new(),
            size_limit: None,
            old: Vec::new(),
            old_count: 0,
        }
    }

    /// Installs extensions: sets of tools that say what each call would do, so the gate can
    /// decide. `rules` are the host's settings, and `always` the permissions the person gave
    /// earlier with [`Answer::Always`], as the host stored them. Fails on a tool or extension name
    /// that is taken. Once extensions are installed, [`Step::Inspect`], [`Step::Approve`] and
    /// [`Step::HandOver`] can come, and text with no mark counts as both outside and private.
    pub fn with_extensions(mut self, list: Vec<Box<dyn Extension>>, rules: Rules, always: Vec<Grant>) -> Result<Agent, AgentError> {
        for ext in list {
            let name = ext.info().name;
            if name.trim().is_empty() || name == "host" || name == "microagent" || self.exts.iter().any(|e| e.info().name == name) {
                return Err(AgentError::DuplicateExtension(name));
            }
            let at = self.exts.len();
            for tool in ext.tools() {
                if [DELEGATE, HELPER, REMEMBER, USE_SKILL, ASK_USER, FIND_TOOL].contains(&tool.name.as_str()) || self.tools.iter().any(|t| t.name == tool.name) {
                    return Err(AgentError::DuplicateTool(tool.name));
                }
                self.ext_tools.push((tool.name.clone(), at));
                self.tools.push(tool);
            }
            let text = ext.guidance();
            if !text.trim().is_empty() {
                self.guidance.push(text.trim().to_owned());
            }
            self.exts.push(ext);
        }
        // Set through the fields, a host could have gone below the floor: it cannot.
        self.rules = rules.clone().after_private(rules.after_private).typing(rules.typing);
        self.grants.extend(always.into_iter().map(|mut g| {
            g.always = true;
            g
        }));
        Ok(self)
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

    /// Hides these private details from the model: every request carries placeholders such as
    /// `[NAME_1]` instead, and a call that names one gets the real detail back before it is judged,
    /// so the person is shown, and the page gets, the real text. A placeholder that stands for
    /// nothing given sends the call back to the model. Once a detail is put back into a call, the
    /// task counts as having read private text. Not kept in a snapshot: give it again after
    /// [`Agent::open`]. Specialists and helpers get the same.
    pub fn with_veil(mut self, veil: Veil) -> Agent {
        self.veil = (!veil.is_empty()).then(|| Arc::new(veil));
        self
    }

    /// A request with the hidden details covered.
    fn veiled(&self, mut r: ModelRequest) -> ModelRequest {
        let Some(v) = &self.veil else { return r };
        r.system = v.cover(&r.system);
        r.prompt = v.cover(&r.prompt);
        for m in &mut r.messages {
            for b in &mut m.content {
                match b {
                    Block::Text(t) => *t = v.cover(t),
                    Block::Call(c) => c.args = v.cover_value(&c.args),
                    Block::File(_) => {}
                }
            }
        }
        r.tools = r.tools.iter().map(|t| v.cover_value(t)).collect();
        r
    }

    /// With extensions, the check for what the model writes for the person: a picture or a link to
    /// an address the task never met is taken out ([`ReplyCheck`]). The final answer is checked
    /// already; use this for anything else of the model's that the app shows. `None` without
    /// extensions.
    pub fn reply_check(&self) -> Option<ReplyCheck> {
        if !self.has_ext() {
            return None;
        }
        Some(ReplyCheck::new(self.lent_seen().all()))
    }

    /// The final answer as it streams in, with pictures and links held until they are checked
    /// ([`CheckedStream`]). Make one for each [`Step::Ask`] whose reply is streamed. Without
    /// extensions it is [`crate::FinalStream`] alone.
    pub fn reply_stream(&self) -> CheckedStream {
        CheckedStream::new(self.reply_check())
    }

    /// Words for the person, with the placeholders the model used put back.
    fn unveiled(&self, text: &str) -> String {
        match &self.veil {
            Some(v) => v.uncover_known(text),
            None => text.to_owned(),
        }
    }

    /// The host's own tools that have no code behind them: those not in `can_run`, the names the
    /// host can run (from a [`crate::Toolbox`], or its own list). Extensions' tools and the agent's
    /// own are not counted. Call it at the start, so a missing one is found before the model calls it.
    pub fn tools_without_code(&self, can_run: &[&str]) -> Vec<String> {
        self.tools.iter().filter(|t| !reserved(&t.name) && self.ext_of(&t.name).is_none() && !can_run.contains(&t.name.as_str())).map(|t| t.name.clone()).collect()
    }

    /// Shows the model only a few tools in full once there are more than `after` of them: those
    /// named in `pinned`, the agent's own, and the ones it finds with a `find_tool` call, which the
    /// agent answers itself (it does not count against the call limit). The others are listed by
    /// name, and cannot be called until found. A found tool goes through the same gate. What was
    /// found is kept in a snapshot; give the same setting again after [`Agent::open`].
    pub fn with_tool_search(mut self, after: usize, pinned: &[&str]) -> Agent {
        self.tools.retain(|t| t.name != FIND_TOOL);
        self.tools.push(find_tool());
        self.search = Some((after, pinned.iter().map(|p| (*p).to_owned()).collect()));
        self
    }

    /// The tools the model may know of: the agent's own, and the lead's when the host limits them.
    fn known(&self) -> impl Iterator<Item = &Tool> {
        self.tools.iter().filter(move |t| KERNEL_TOOLS.contains(&t.name.as_str()) || self.lead.as_ref().is_none_or(|l| l.contains(&t.name)))
    }

    /// Whether only some tools are shown now: there are more than the host's number.
    fn searching(&self) -> bool {
        self.search.as_ref().is_some_and(|(after, _)| self.known().filter(|t| !KERNEL_TOOLS.contains(&t.name.as_str())).count() > *after)
    }

    /// A tool listed by name only, until it is found.
    fn hidden(&self, t: &Tool) -> bool {
        let Some((_, pinned)) = &self.search else { return false };
        !KERNEL_TOOLS.contains(&t.name.as_str()) && !pinned.contains(&t.name) && !self.found.contains(&t.name) && self.searching()
    }

    /// The tools the lead model works with.
    fn visible(&self) -> impl Iterator<Item = &Tool> {
        let searching = self.searching();
        self.known().filter(move |t| (t.name != FIND_TOOL || searching) && !self.hidden(t))
    }

    /// For a `delegate` call: a new agent for that specialist, already started, with the first
    /// step. It has only the specialist's tools, needs no plan, and has `delegate_calls` calls.
    /// Run it like any agent, then give the parent `agent.result(call.id, ..)`.
    pub fn start_child(&self, call: &ToolCall) -> Result<(Agent, Step), String> {
        if call.name != DELEGATE {
            return Err(format!("{} is not a delegation", call.name));
        }
        if self.has_ext() {
            return Err("with extensions, the agent runs its specialists itself".into());
        }
        let mut child = self.make_child(call)?;
        let step = child.start(call.args["task"].as_str().unwrap_or(""), call.args["context"].as_str().unwrap_or(""));
        Ok((child, step))
    }

    /// A specialist for this delegation, not yet started.
    fn make_child(&self, call: &ToolCall) -> Result<Agent, String> {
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
        child.talk.helper = true;
        child.protocol = self.protocol.clone();
        child.history = self.history.clone();
        child.veil = self.veil.clone();
        Ok(child)
    }

    /// Hands the shared things to a specialist: extensions, rules, permissions, kept yeses, marks,
    /// known addresses and the step counter, so its calls pass the same gate.
    fn lend(&mut self, child: &mut Agent) {
        child.exts = std::mem::take(&mut self.exts);
        child.ext_tools = self.ext_tools.clone();
        child.guidance = self.guidance.clone();
        child.rules = self.rules.clone();
        child.grants = std::mem::take(&mut self.grants);
        child.kept = std::mem::take(&mut self.kept);
        child.marks = std::mem::replace(&mut self.marks, Marks::none());
        child.seen = std::mem::take(&mut self.seen);
        child.handed = std::mem::take(&mut self.handed);
        child.next_id = self.next_id;
        child.crowd.claims = std::mem::take(&mut self.crowd.claims);
    }

    /// And takes them back, with everything the specialist read.
    fn take_back(&mut self, child: &mut Agent) {
        self.exts = std::mem::take(&mut child.exts);
        self.grants = std::mem::take(&mut child.grants);
        self.kept = std::mem::take(&mut child.kept);
        self.marks = std::mem::replace(&mut child.marks, Marks::none());
        self.seen = std::mem::take(&mut child.seen);
        self.handed = std::mem::take(&mut child.handed);
        self.next_id = self.next_id.max(child.next_id);
        self.crowd.claims = std::mem::take(&mut child.crowd.claims);
    }

    /// With extensions, a delegation is run here, not by the host.
    fn start_specialist(&mut self, call: ToolCall) -> Step {
        let mut child = match self.make_child(&call) {
            Ok(c) => c,
            Err(why) => {
                let text = format!("Error: {why}");
                return self.conclude(call, text, Vec::new());
            }
        };
        child.id = AgentId(self.next_agent);
        self.next_agent += 1;
        self.lend(&mut child);
        self.child_name = call.args["to"].as_str().unwrap_or("").to_owned();
        self.trace.push(Event { kind: "specialist", text: format!("{} is agent {}", self.child_name, child.id.0) });
        self.phase = Phase::Tool(call.clone());
        let step = child.start(call.args["task"].as_str().unwrap_or(""), call.args["context"].as_str().unwrap_or(""));
        self.child = Some(Box::new(child));
        self.after_child(step)
    }

    /// A step from the specialist: passed on, unless it is done; then the lead goes on.
    fn after_child(&mut self, step: Step) -> Step {
        self.revision += 1;
        let Step::Done(o) = step else {
            return step;
        };
        let mut child = self.child.take().expect("a specialist is at work");
        self.take_back(&mut child);
        self.spans.append(&mut child.spans);
        for e in child.trace.drain(..) {
            self.trace.push(Event { kind: e.kind, text: format!("[{}] {}", self.child_name, e.text) });
        }
        let Phase::Tool(call) = self.phase.clone() else {
            return self.resume();
        };
        let text = match &o.stop {
            Stop::Done => o.summary.clone(),
            other => format!("Error: the specialist {}", other.label()),
        };
        self.trace.push(Event { kind: "result", text: text.clone() });
        self.conclude(call, text, Vec::new())
    }

    /// The specialist at work, with extensions: its agent number and name.
    pub fn specialist(&self) -> Option<(AgentId, &str)> {
        self.child.as_ref().map(|c| (c.id, self.child_name.as_str()))
    }

    /// Begins the task. `context` is whatever the model should know first (what is open, a
    /// document's text). Returns the first step, which is always [`Step::Ask`].
    pub fn start(&mut self, task: &str, context: &str) -> Step {
        self.start_with(task, context, Vec::new())
    }

    /// [`Agent::start`] with files that go with the task. Every [`ModelRequest`] carries them.
    pub fn start_with(&mut self, task: &str, context: &str, attachments: Vec<Attachment>) -> Step {
        self.start_marked(task, context, attachments, None)
    }

    /// Begins the task, saying what the context and attachments contain. Once an extension is
    /// installed, anything not marked counts as both outside and private, which makes the agent ask
    /// before any text leaves.
    pub fn begin(&mut self, input: Input) -> Step {
        if !matches!(self.phase, Phase::Idle) {
            return self.resume();
        }
        let mut marks = Marks::none();
        if !input.context.trim().is_empty() {
            marks.add(&input.context_marks.clone().unwrap_or_else(Marks::both));
        }
        let mut files = Vec::new();
        for (file, m) in input.attachments {
            marks.add(&m.unwrap_or_else(Marks::both));
            files.push(file);
        }
        self.start_marked(&input.task, &input.context, files, Some(marks))
    }

    fn start_marked(&mut self, task: &str, context: &str, attachments: Vec<Attachment>, marks: Option<Marks>) -> Step {
        self.revision += 1;
        if self.has_ext() && !matches!(self.phase, Phase::Idle) {
            // A task is under way: starting another would drop a call that may be out.
            return self.resume();
        }
        self.task = task.trim().to_owned();
        self.context = context.trim().to_owned();
        self.attachments = attachments;
        if self.has_ext() {
            // A specialist's task is the lead model's words, not the person's.
            let person = self.id == AgentId(0);
            if person {
                for a in addresses_in(&self.task) {
                    self.seen.give(&a);
                }
            }
            let given = marks.unwrap_or_else(|| if self.context.is_empty() && self.attachments.is_empty() { Marks::none() } else { Marks::both() });
            let task_marks = if person { Marks::none() } else { Marks::both() };
            self.marks.add(&task_marks);
            self.marks.add(&given);
            let (task, context) = (self.task.clone(), self.context.clone());
            let memory = self.memory.join("\n");
            let mem_marks = self.rules.memory.clone();
            if !self.memory.is_empty() {
                self.marks.add(&mem_marks);
            }
            for e in &mut self.exts {
                e.saw(&task, &task_marks);
                if !context.is_empty() {
                    e.saw(&context, &given);
                }
                if !memory.is_empty() {
                    e.saw(&memory, &mem_marks);
                }
            }
        }
        if self.cfg.chat {
            self.context_aside();
            self.turns.push(Turn::Person(self.task.clone()));
        }
        self.ask()
    }

    /// In a conversation with messages, what is open in the app goes with the person's words.
    fn context_aside(&mut self) {
        if self.cfg.messages && !self.context.is_empty() {
            self.turns.push(Turn::Aside(format!("What is open in the app now:\n{}", self.context)));
        }
    }

    /// The person's answer to a [`Step::Question`].
    pub fn answer(&mut self, text: &str) -> Step {
        if let Some(i) = self.crowd.member_now() {
            return self.pass(i, |a| a.answer(text));
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.answer(text);
            return self.after_child(st);
        }
        self.revision += 1;
        if !matches!(self.phase, Phase::Question(_)) {
            return self.resume();
        }
        self.trace.push(Event { kind: "answer", text: text.trim().to_owned() });
        let raw = std::mem::take(&mut self.pending_raw);
        self.push_model(raw);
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
        self.say_marked(text, context, None)
    }

    /// Like [`Agent::say`], saying what the context contains.
    pub fn say_marked(&mut self, text: &str, context: &str, context_marks: Option<Marks>) -> Step {
        self.revision += 1;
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
        self.plan_grants.clear();
        self.approved = !self.cfg.require_plan;
        self.confirmed = false;
        self.calls = 0;
        self.talk.spent = Usage::default();
        self.talk.cost = 0.0;
        self.talk.warned = false;
        self.talk.last = None;
        self.calls_before_plan = 0;
        self.small_used = 0;
        self.crowd.started = 0;
        self.bad = 0;
        self.final_data = Value::Null;
        self.pending_raw.clear();
        self.queue.clear();
        self.batch_done.clear();
        self.batch_reply.clear();
        self.grants.retain(|g| g.always);
        self.kept.clear();
        self.open = None;
        self.rest.clear();
        self.batch_stop = false;
        for c in self.unsettled.take().into_iter().chain(std::mem::take(&mut self.crowd.unsettled)) {
            let note = format!("The last task was stopped while this was under way, so it may or may not have happened: {}. Check before doing it again.", c.summary);
            self.turns.push(told(note));
        }
        if self.has_ext() {
            for a in addresses_in(&self.task) {
                self.seen.give(&a);
            }
            let given = context_marks.unwrap_or_else(Marks::both);
            if !self.context.is_empty() {
                self.marks.add(&given);
            }
            let (task, context) = (self.task.clone(), self.context.clone());
            for e in &mut self.exts {
                e.saw(&task, &Marks::none());
                if !context.is_empty() {
                    e.saw(&context, &given);
                }
            }
        }
        self.context_aside();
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
        self.reply_with(Reply::text(text))
    }

    /// Gives the model's reply with what came with it: tool calls made natively (with the
    /// provider's own ids and message, which go back to it as they came), what it cost and how
    /// long it took. See [`Reply::from_openai`] and the others. Returns the next step.
    pub fn reply_with(&mut self, reply: Reply) -> Step {
        if let Some(i) = self.crowd.member_now() {
            // Every agent's requests count against the task's limits.
            if let Some(u) = reply.usage {
                self.count(u);
            }
            return self.pass(i, |a| a.reply_with(reply));
        }
        if self.child.is_some() {
            // A specialist's requests count against the task's limits too.
            if let Some(u) = reply.usage {
                self.count(u);
            }
            let c = self.child.as_mut().expect("there is a specialist");
            let st = c.reply_with(reply);
            return self.after_child(st);
        }
        self.revision += 1;
        if !matches!(self.phase, Phase::Model) {
            return self.resume();
        }
        let read = {
            let form = self.form();
            self.protocol.read(&reply, &form)
        };
        // The protocol knows only the tools shown: one listed by name only is named as such.
        let read = read.map_err(|why| self.not_found_yet(why)).and_then(|m| self.take(m));
        let result = match &read {
            Err(_) => "unusable",
            Ok(Action::Plan(..)) => "plan",
            Ok(Action::Tool { .. }) => "call",
            Ok(Action::Batch(_)) => "calls",
            Ok(Action::Final(..)) => "final",
        };
        self.model_span(result, reply.usage, reply.ms);
        // The reply as the old prompt shows it: its words, or its native calls as JSON.
        let text = if reply.calls.is_empty() { reply.text.clone() } else { calls_json(&reply.calls) };
        self.talk.shrunk = false;
        self.talk.attempt = 0;
        if let Some(u) = reply.usage {
            self.count(u);
        }
        self.talk.native = self.native_of(reply);
        match read {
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
                if self.has_ext() && self.carries_hidden(&action) {
                    // A detail the host hid is private: what carries it follows the data rule.
                    self.marks.add(&Marks::private());
                }
                self.act(action, &text)
            }
        }
    }

    /// The native part of a reply, with an id for each call that came without one. The reply's
    /// words are kept apart for reading when it made no call.
    fn native_of(&mut self, reply: Reply) -> Option<Native> {
        if reply.calls.is_empty() {
            return None;
        }
        let mut calls = reply.calls;
        for c in &mut calls {
            if c.id.is_empty() {
                self.talk.ids += 1;
                c.id = format!("call_{}", self.talk.ids);
            }
        }
        Some(Native { text: reply.text, calls, raw: reply.raw, from: reply.from })
    }

    /// What the protocol read, with each call's tool found among those the model may call now and
    /// its arguments checked.
    fn take(&self, m: Move) -> Result<Action, String> {
        let check = |name: &str, args: &Value| -> Result<Value, String> {
            let tool = self.visible().find(|t| t.name == name).ok_or_else(|| {
                let names: Vec<&str> = self.visible().map(|t| t.name.as_str()).collect();
                self.not_found_yet(format!("there is no tool called {name}; the tools are {}", names.join(", ")))
            })?;
            // The hidden details go back in before the call is checked and judged: a placeholder
            // never reaches a page.
            match &self.veil {
                Some(v) => tool.check(&v.uncover_value(args)?),
                None => tool.check(args),
            }
        };
        Ok(match m {
            Move::Plan(steps) => Action::Plan(steps, Vec::new()),
            Move::PlanWith { steps, places } => Action::Plan(steps, places),
            Move::Final { text, data } => Action::Final(text, data),
            Move::Call { name, args } => {
                let args = check(&name, &args)?;
                Action::Tool { name, args }
            }
            Move::Calls(list) => {
                if self.cfg.max_batch <= 1 {
                    return Err(r#"one tool call per reply: {"tool":"<name>","args":{...}}"#.into());
                }
                if list.len() > self.cfg.max_batch {
                    return Err(format!("at most {} calls at once", self.cfg.max_batch));
                }
                let mut calls = Vec::new();
                for (name, args) in list {
                    let args = check(&name, &args)?;
                    if [REMEMBER, USE_SKILL, ASK_USER, FIND_TOOL].contains(&name.as_str()) {
                        return Err(format!("{name} goes in a reply of its own, not in a list of calls"));
                    }
                    calls.push((name, args));
                }
                if calls.is_empty() {
                    return Err("tools is empty; name at least one call".into());
                }
                if calls.len() == 1 {
                    let (name, args) = calls.remove(0);
                    Action::Tool { name, args }
                } else {
                    Action::Batch(calls)
                }
            }
        })
    }

    /// Whether a call of this action carries a detail the veil hid.
    fn carries_hidden(&self, action: &Action) -> bool {
        let Some(v) = &self.veil else { return false };
        let hides = |args: &Value| v.cover_value(args) != *args;
        match action {
            Action::Tool { args, .. } => hides(args),
            Action::Batch(calls) => calls.iter().any(|(_, a)| hides(a)),
            _ => false,
        }
    }

    /// "No tool called X", said of a tool listed by name only, becomes "find it first".
    fn not_found_yet(&self, why: String) -> String {
        let name = why.strip_prefix("there is no tool called ").and_then(|r| r.split(';').next()).unwrap_or("");
        if !name.is_empty() && self.known().any(|t| t.name == name && self.hidden(t)) {
            return format!("{name} is not in your list yet: find it with {FIND_TOOL} first, then call it");
        }
        why
    }

    /// What the agent allows now, for the protocol.
    fn form(&self) -> Form<'_> {
        Form {
            tools: self.visible().map(|t| (t, self.ext_of(&t.name).is_some())).collect(),
            chat: self.cfg.chat,
            require_plan: self.cfg.require_plan,
            look_first: self.cfg.look_first,
            small_edits: self.cfg.small_edits,
            max_plan_steps: self.cfg.max_plan_steps,
            max_batch: self.cfg.max_batch,
            skills: !self.skills.is_empty(),
            questions: self.questions_on,
        }
    }

    /// Sets how tools are shown to the model and its replies read: [`TextProtocol`] (the default)
    /// or [`crate::NativeProtocol`], or your own. A native protocol also turns on [`Config::messages`].
    /// Not kept in a snapshot: set it again on a restored agent. Specialists use the same.
    pub fn with_protocol(mut self, protocol: impl Protocol + 'static) -> Agent {
        if protocol.native() {
            self.cfg.messages = true;
        }
        self.protocol = Arc::new(protocol);
        self
    }

    /// The protocol's name: `text`, `native`, or your own's.
    pub fn protocol(&self) -> &str {
        self.protocol.name()
    }

    /// Puts the model's turn into the history, with the native calls of the reply if it had them.
    fn push_model(&mut self, text: String) {
        let turn = match self.talk.native.take() {
            Some(n) => Turn::Model(calls_json(&n.calls), Some(Box::new(n))),
            None => Turn::Model(text, None),
        };
        self.turns.push(turn);
    }

    /// The person's answer to a [`Step::Plan`]. A yes here gives no permissions: see
    /// [`Agent::approve_plan_with`].
    pub fn approve_plan(&mut self, yes: bool) -> Step {
        self.approve_plan_with(yes, false)
    }

    /// The places and actions the open plan names, as the permissions a yes to them would give
    /// ([`Agent::approve_plan_with`]): show them with the plan. Empty when the plan names none, has
    /// no extension's tool, or was made after outside text was read.
    pub fn plan_permissions(&self) -> &[Grant] {
        &self.plan_grants
    }

    /// The person's answer to a [`Step::Plan`], and whether they also allow its places
    /// ([`Agent::plan_permissions`]) for this task. Each one then counts as a "for this task" yes on
    /// its place: acting, making and changing there are not asked again. Sending, buying, deleting,
    /// overwriting and signing still ask every time.
    pub fn approve_plan_with(&mut self, yes: bool, permissions: bool) -> Step {
        self.revision += 1;
        if !matches!(self.phase, Phase::PlanApproval) {
            return self.resume();
        }
        let offered = std::mem::take(&mut self.plan_grants);
        if !yes {
            return self.finish(Stop::Declined, String::new());
        }
        if permissions {
            for g in offered {
                self.trace.push(Event { kind: "permission", text: format!("from the plan: {} on {} ({})", g.extension, g.place, g.effects.iter().map(|e| e.name()).collect::<Vec<_>>().join(", ")) });
                if !self.grants.contains(&g) {
                    self.grants.push(g);
                }
            }
        }
        self.approved = true;
        self.calls_before_plan = self.calls;
        if self.cfg.chat {
            self.turns.push(told("The person approved the plan. Carry it out.".into()));
        } else if self.cfg.messages {
            self.turns.push(Turn::Aside(self.plan_text("The person approved the plan. Carry it out:")));
        }
        self.ask()
    }

    /// The permissions a plan's places would give, kept with the open plan. None after outside text.
    fn offer_plan_grants(&mut self, places: &[PlanPlace]) {
        self.plan_grants.clear();
        if places.is_empty() || !self.has_ext() {
            return;
        }
        if self.marks.outside {
            self.trace.push(Event { kind: "plan", text: "its places give no permission: outside text was read before it was made".into() });
            return;
        }
        let names: Vec<(String, String)> = self.ext_tools.iter().filter_map(|(t, i)| self.all_exts().get(*i).map(|e| (t.clone(), e.info().name))).collect();
        self.plan_grants = crate::plan::grants_for(places, |tool| names.iter().find(|(t, _)| t == tool).map(|(_, n)| n.clone()));
    }

    /// The output of a [`Step::Run`], with the call's `id`.
    pub fn result(&mut self, id: u32, out: ToolOutput) -> Step {
        if let Some(i) = self.crowd.member_with(id) {
            return self.pass(i, |a| a.result(id, out));
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.result(id, out);
            return self.after_child(st);
        }
        self.revision += 1;
        let (Phase::Tool(call) | Phase::Check(call)) = self.phase.clone() else {
            return self.resume();
        };
        if call.id != id {
            return self.resume();
        }
        let declined = !out.ok && out.text == ToolOutput::declined().text;
        if declined {
            self.kept.clear();
        }
        self.tool_span(&call, if declined { "declined" } else if out.ok { "ok" } else { "error" }, out.ms);
        let out = self.take_in(&call, out);
        let text = out.for_model();
        let pictures = out.pictures;
        // Each picture's line goes after the result's words.
        let kept: Vec<Kept> = pictures.iter().map(|p| Kept { at: text.len(), file: p.clone(), ext: false }).collect();
        self.trace.push(Event { kind: "result", text: with_lines(&text, &kept, true) });
        self.conclude(call, text, pictures)
    }

    /// A call is over, with this text for the model: into the history, or, in a batch, on to the
    /// next call.
    fn conclude(&mut self, call: ToolCall, text: String, pictures: Vec<Attachment>) -> Step {
        self.revision += 1;
        if self.in_batch() {
            self.batch_done.push((call, text, pictures));
            if !self.queue.is_empty() {
                let next = self.queue.remove(0);
                self.phase = Phase::Tool(next.clone());
                return Step::Run(next);
            }
            return self.next_in_batch();
        }
        self.push_model(json!({"tool": call.name, "args": call.args}).to_string());
        let ext = self.ext_of(&call.name).is_some();
        let pics: Vec<Kept> = pictures.into_iter().map(|file| Kept { at: text.len(), file, ext }).collect();
        self.turns.push(Turn::Result(text, pics));
        self.keep_newest_pictures();
        self.ask()
    }

    fn in_batch(&self) -> bool {
        !self.batch_reply.is_empty()
    }

    /// The next call of a batch, with extensions: each is judged when its turn comes, and after
    /// the first one that changes something, the extensions' calls wait for the model to look again.
    fn next_in_batch(&mut self) -> Step {
        while !self.rest.is_empty() {
            let (name, args) = self.rest.remove(0);
            let ext = self.ext_of(&name);
            let skip = if !self.visible().any(|t| t.name == name) {
                Some("Not done: that tool is not available now.")
            } else if (ext.is_some() || name == DELEGATE || name == HELPER) && self.batch_stop {
                Some("Not done: an earlier call in this list may have changed what it was for. Look again, then ask for it again.")
            } else if self.calls >= self.cfg.max_calls {
                Some("Not done: no calls are left.")
            } else {
                None
            };
            if let Some(why) = skip {
                let mut call = ToolCall::new(&name, args);
                call.summary = self.summary_for(&name, &call.args);
                self.trace.push(Event { kind: "result", text: why.into() });
                self.batch_done.push((call, why.to_owned(), Vec::new()));
                continue;
            }
            if self.crowd.hands_over(&name) {
                // Started side by side, as many as the host allows; the rest of the list goes on.
                if self.crowd.full() {
                    self.rest.insert(0, (name, args));
                    self.phase = Phase::Waiting;
                    return self.next_ready();
                }
                self.start_in_batch(name, args);
                continue;
            }
            return match ext {
                Some(i) => self.start_ext(name, args, i),
                None => self.start_host(name, args),
            };
        }
        if !self.crowd.members.is_empty() {
            // Agents side by side are still at work: the batch is over when they are.
            self.phase = Phase::Waiting;
            return self.next_ready();
        }
        // The whole batch is over: one turn for the reply, one for all its results, each call's
        // pictures under its own result.
        let (mut joined, mut pics) = (String::new(), Vec::new());
        let mut split: Vec<(String, Vec<Kept>)> = Vec::new();
        let done = std::mem::take(&mut self.batch_done);
        for (i, (c, r, shown)) in done.into_iter().enumerate() {
            let ext = self.ext_of(&c.name).is_some();
            split.push((r.clone(), shown.iter().map(|file| Kept { at: r.len(), file: file.clone(), ext }).collect()));
            if i > 0 {
                joined.push_str("\n\n");
            }
            joined.push_str(&format!("{}. {} {}\n{r}", i + 1, c.name, c.args));
            pics.extend(shown.into_iter().map(|file| Kept { at: joined.len(), file, ext }));
        }
        self.batch_stop = false;
        let reply = std::mem::take(&mut self.batch_reply);
        if self.talk.native.as_ref().is_some_and(|n| n.calls.len() == split.len()) {
            // Native calls: each result goes back with its own call's id.
            self.push_model(reply);
            for (text, pics) in split {
                self.turns.push(Turn::Result(text, pics));
            }
            self.keep_newest_pictures();
            return self.ask();
        }
        self.push_model(reply);
        self.turns.push(Turn::Result(joined, pics));
        self.keep_newest_pictures();
        self.ask()
    }

    /// Drops every picture tool results gave back, leaving the lines that name them: for an app
    /// that changed what a picture may show (a new rule about what must not leave the device), or
    /// that keeps its snapshots small. Later results bring pictures as before.
    pub fn forget_pictures(&mut self) {
        self.revision += 1;
        if self.cfg.messages {
            // The pictures leave earlier messages: a planned cut.
            let from = self.talk.from;
            self.cut_at(from);
        }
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
    ///
    /// With messages, pictures are dropped rarely, several at a time: only when twice the limit are
    /// carried, down to the limit, as a planned cut. The old prompt still shows the newest only.
    fn keep_newest_pictures(&mut self) {
        let carried = self.turns.iter().map(|t| if let Turn::Result(_, pics) = t { pics.iter().filter(|p| !p.file.data.is_empty()).count() } else { 0 }).sum::<usize>();
        if carried <= self.cfg.max_pictures {
            return;
        }
        if self.cfg.messages {
            if carried <= self.cfg.max_pictures * 2 {
                return;
            }
            let from = self.talk.from;
            self.cut_at(from);
        }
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
        if let Some(i) = self.crowd.member_now() {
            return self.pass(i, |a| a.summary(text));
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.summary(text);
            return self.after_child(st);
        }
        self.revision += 1;
        let Phase::Summarize(n) = self.phase else {
            return self.resume();
        };
        let text: String = strip_thinking(text).trim().chars().take(2000).collect();
        if text.is_empty() {
            return self.summary_failed();
        }
        self.model_span("summary", None, None);
        self.trace.push(Event { kind: "summary", text: text.clone() });
        self.turns.drain(..n.min(self.turns.len()));
        self.summary = text;
        self.since_summary = self.real_turns();
        if self.cfg.messages {
            self.cut_after_drop(0, true);
        }
        self.ask()
    }

    /// The summary could not be made. The old steps are dropped instead, and the task goes on.
    pub fn summary_failed(&mut self) -> Step {
        if let Some(i) = self.crowd.member_now() {
            return self.pass(i, |a| a.summary_failed());
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.summary_failed();
            return self.after_child(st);
        }
        self.revision += 1;
        let Phase::Summarize(n) = self.phase else {
            return self.resume();
        };
        self.trace.push(Event { kind: "summary", text: "could not be made; the older steps were dropped".into() });
        self.turns.drain(..n.min(self.turns.len()));
        self.since_summary = self.real_turns();
        if self.cfg.messages {
            self.cut_after_drop(0, true);
        }
        self.ask()
    }

    /// Your app looked at a finished task and does not accept it (a check failed). Sends the
    /// model back to work with `why` as the latest result. Only works right after [`Step::Done`]
    /// with [`Stop::Done`]; anything else returns the current step unchanged.
    pub fn reject_final(&mut self, why: &str) -> Step {
        if let Some(c) = self.child.as_mut() {
            let st = c.reject_final(why);
            return self.after_child(st);
        }
        self.revision += 1;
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
        if let Some(i) = self.crowd.member_now() {
            return self.pass(i, |a| a.fail(why));
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.fail(why);
            return self.after_child(st);
        }
        self.revision += 1;
        self.finish(Stop::Failed(why.to_owned()), String::new())
    }

    /// Ends the task now, for example when the person presses Stop. It never waits: a call that was
    /// handed over and not yet answered is in [`Outcome::unsettled`]. Permissions for the task end.
    pub fn stop(&mut self) -> Step {
        self.revision += 1;
        if !self.crowd.members.is_empty() {
            return self.stop_all();
        }
        if let Some(mut child) = self.child.take() {
            // The specialist ends with the lead; a call it had under way is the task's.
            let under = match child.stop() {
                Step::Done(o) => o.unsettled,
                _ => None,
            };
            self.take_back(&mut child);
            self.open = None;
            self.grants.retain(|g| g.always);
            self.kept.clear();
            self.unsettled = under.clone();
            let step = self.finish(Stop::Stopped, String::new());
            if let (Some(u), Phase::Done(o)) = (under, &mut self.phase) {
                o.unsettled = Some(u);
                return Step::Done(o.clone());
            }
            return step;
        }
        let under_way = match &self.phase {
            Phase::Tool(c) | Phase::Check(c) => Some(c.clone()),
            Phase::HandOver(h) => {
                let mut c = self.open_call(h.id);
                c.judged = Some(h.judged.clone());
                Some(c)
            }
            _ => None,
        };
        self.open = None;
        self.rest.clear();
        self.batch_stop = false;
        self.grants.retain(|g| g.always);
        let step = self.finish(Stop::Stopped, String::new());
        if under_way.is_none() {
            return step;
        }
        self.unsettled = under_way.clone();
        match &mut self.phase {
            Phase::Done(o) => {
                o.unsettled = under_way;
                Step::Done(o.clone())
            }
            _ => step,
        }
    }

    /// The step the agent is waiting on. Safe to call at any time, and what you call after
    /// [`Agent::restore`]. Calling a method at the wrong time also just returns this.
    pub fn resume(&mut self) -> Step {
        if let Some(c) = self.child.as_mut() {
            return c.resume();
        }
        if !self.crowd.members.is_empty() {
            return self.next_ready();
        }
        self.own_step()
    }

    /// The lead's own step, whatever the agents beside it are doing.
    fn own_step(&mut self) -> Step {
        match self.phase.clone() {
            Phase::Idle => self.finish(Stop::Failed("the task was never started".into()), String::new()),
            Phase::Model => Step::Ask(self.request()),
            Phase::Summarize(n) => Step::Summarize(self.summary_request(n)),
            Phase::PlanApproval => Step::Plan(self.plan.clone()),
            Phase::Tool(call) => Step::Run(call),
            Phase::Question(q) => Step::Question(q),
            Phase::Done(o) => Step::Done(o),
            Phase::Inspect(s) => Step::Inspect(s),
            Phase::Approve(a) => Step::Approve(a),
            Phase::HandOver(h) => Step::HandOver(h),
            Phase::Check(c) => Step::Check(c),
            Phase::Waiting => self.after_members(),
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
        for text in std::mem::take(&mut self.talk.news) {
            self.turns.push(Turn::Person(text));
        }
        self.hand_off_old();
        if let Some(stop) = self.over() {
            if self.cfg.reserve && self.talk.last.is_none() {
                return self.last_reply(stop);
            }
            return self.finish(stop, String::new());
        }
        if self.cfg.reserve && !self.talk.warned && self.near() {
            self.talk.warned = true;
            self.turns.push(told("This task is near its limit. Finish soon with what you have: do only what matters most, then give the final answer.".into()));
        }
        if self.cfg.messages {
            self.recut();
        }
        if self.cfg.summarize {
            if let Some(n) = self.fold_count() {
                self.phase = Phase::Summarize(n);
                return Step::Summarize(self.summary_request(n));
            }
        }
        self.phase = Phase::Model;
        Step::Ask(self.request())
    }

    /// Keeps the history a task saves under a size: past [`Agent::with_size_limit`], the oldest
    /// steps the model is no longer shown leave it, for the host to take with
    /// [`Agent::take_old_steps`] and store. The model sees what it saw before: the newest steps
    /// that fit, and a note that earlier ones were left out (or the summary, with summaries on).
    /// Steps still shown are never handed off, so the limit is reached only as far as the history
    /// the model is shown ([`Config::history_chars`]) allows. Off by default; not kept in a snapshot.
    pub fn with_size_limit(mut self, chars: usize) -> Agent {
        self.size_limit = Some(chars);
        self
    }

    /// The old steps handed off since the last call, oldest first, each as the model was shown it
    /// (`You: …`, `Result: …`, `Person: …`). Store them where the host keeps the task's record: they
    /// are no longer in the snapshot once taken.
    pub fn take_old_steps(&mut self) -> Vec<String> {
        std::mem::take(&mut self.old)
    }

    /// Hands the oldest steps no longer shown to the host, while the history is over the limit.
    fn hand_off_old(&mut self) {
        let Some(limit) = self.size_limit else { return };
        let mut total: usize = self.turns.iter().map(|t| Agent::len_of(t) + if let Turn::Aside(a) = t { a.len() } else { 0 }).sum();
        if total <= limit {
            return;
        }
        // Only what neither the old prompt nor the messages show any more.
        let mut shown = self.window_start();
        if self.cfg.messages {
            shown = shown.min(self.talk.from);
        }
        let mut k = 0;
        while k < shown && total > limit {
            let t = &self.turns[k];
            total -= Agent::len_of(t) + if let Turn::Aside(a) = t { a.len() } else { 0 };
            k += 1;
        }
        // A result goes with the call before it.
        while k < shown && matches!(self.turns[k], Turn::Result(..)) {
            k += 1;
        }
        if k == 0 {
            return;
        }
        let real = self.turns[..k].iter().filter(|t| !matches!(t, Turn::Aside(_))).count();
        for t in self.turns.drain(..k) {
            self.old.push(match t {
                Turn::Model(m, _) => format!("You: {m}"),
                Turn::Result(r, pics) => format!("Result: {}", with_lines(&r, &pics, false)),
                Turn::Person(p) => format!("Person: {p}"),
                Turn::Aside(a) => format!("Note: {a}"),
            });
        }
        self.old_count += k;
        self.talk.from -= k.min(self.talk.from);
        self.since_summary = self.since_summary.saturating_sub(real);
        self.trace.push(Event { kind: "old", text: format!("{k} old steps handed to the host") });
    }

    fn len_of(t: &Turn) -> usize {
        match t {
            Turn::Model(s, _) | Turn::Person(s) => s.len() + 8,
            Turn::Result(s, pics) => s.len() + 8 + lines_len(pics),
            // Not in the old prompt, so not in its size.
            Turn::Aside(_) => 0,
        }
    }

    /// Where the person's latest message is in the history (a conversation only), if it still is.
    fn last_person(&self) -> Option<usize> {
        self.turns.iter().rposition(|t| matches!(t, Turn::Person(_)))
    }

    /// Where the history the model is shown starts: the newest turns that fit in `history_chars`, but
    /// never fewer than two and never starting on a result.
    fn window_start(&self) -> usize {
        // The length of the line the model reads: its label and the text.
        self.tail_start(self.cfg.history_chars, |t| match t {
            Turn::Model(s, _) => s.len() + "You: ".len(),
            Turn::Result(s, pics) => s.len() + "Result: ".len() + lines_len(pics),
            Turn::Person(s) => s.len() + "Person: ".len(),
            Turn::Aside(_) => 0,
        })
    }

    /// Where the newest turns that fit in `room` start: never fewer than two and never on a result.
    /// Asides, which the old prompt never shows, are not counted, and the ones just before the
    /// start go with it, so the old prompt is the same with them or without.
    fn tail_start(&self, room: usize, len: impl Fn(&Turn) -> usize) -> usize {
        let (mut keep, mut size, mut from) = (0, 0, 0);
        for (i, t) in self.turns.iter().enumerate().rev() {
            if matches!(t, Turn::Aside(_)) {
                continue;
            }
            if size + len(t) > room && keep >= 2 {
                break;
            }
            size += len(t);
            keep += 1;
            from = i;
        }
        if keep == 0 {
            return 0;
        }
        while from > 0 && matches!(self.turns[from], Turn::Result(..) | Turn::Aside(_)) {
            from -= 1;
        }
        while from > 0 && matches!(self.turns[from - 1], Turn::Aside(_)) {
            from -= 1;
        }
        from
    }

    /// How many turns the old prompt can show: all but the asides.
    fn real_turns(&self) -> usize {
        self.turns.iter().filter(|t| !matches!(t, Turn::Aside(_))).count()
    }

    /// Whether the text of a loaded skill is still in the history the model is shown.
    fn skill_in_view(&self, name: &str) -> bool {
        let label = format!("Skill {name}:");
        self.turns.iter().skip(self.window_start()).any(|t| matches!(t, Turn::Result(r, _) if r.starts_with(&label)))
    }

    /// A call that only looks: a tool that reads, when [`Config::look_first`] is on. Handing work
    /// to a specialist is not looking, whatever the tool's own risk.
    fn may_look(&self, name: &str) -> bool {
        self.cfg.look_first && name != DELEGATE && name != HELPER && self.visible().any(|t| t.name == name && t.risk == Risk::Read)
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
        let real = self.real_turns();
        if total <= self.cfg.history_chars || real < 4 || real < self.since_summary + MIN_TURNS_BETWEEN_SUMMARIES {
            return None;
        }
        let from = self.tail_start(self.cfg.history_chars / 2, Agent::len_of);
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
                Turn::Model(m, _) => p.push_str(&format!("You: {m}\n")),
                Turn::Result(r, pics) => p.push_str(&format!("Result: {}\n", with_lines(r, pics, false))),
                Turn::Person(m) => p.push_str(&format!("Person: {m}\n")),
                Turn::Aside(_) => {}
            }
        }
        p.push_str("\nWrite the new summary now.");
        let system = if chat {
            "You keep notes on a conversation so it can go on later. Write a short factual summary (under 250 words) of what the person asked and decided, the facts and choices they gave (names, numbers, dates), what was done or made (with exact names and cell references), and what is still open. Reply with the summary only."
        } else {
            "You keep notes on a task so work can continue later. Write a short factual summary (under 200 words) of what has been done, what was found, and what is still to do. Keep exact names, numbers, cell references and file names. Reply with the summary only."
        };
        self.veiled(ModelRequest { attachments: Vec::new(), system: system.into(), prompt: p, max_tokens: self.cfg.max_tokens, pictures: Vec::new(), job: Job::Summary, ..ModelRequest::default() })
    }

    fn finish(&mut self, stop: Stop, summary: String) -> Step {
        self.trace.push(Event { kind: "stop", text: stop.label() });
        // A conversation goes on after a task that did not end well: the model is told how it ended.
        if self.cfg.chat && stop != Stop::Done {
            self.turns.push(told(format!("That task ended: {}.", stop.label())));
        }
        let mut data = std::mem::take(&mut self.final_data);
        let mut summary = summary;
        if let Some(v) = &self.veil {
            // The person reads the real words.
            summary = v.uncover_known(&summary);
            data = crate::veil::map_known(v, &data);
        }
        if let Some(check) = self.reply_check().filter(|_| !self.talk.helper) {
            // The person's app may show the answer: no picture or link the task never met.
            let (clean, mut removed) = check.clean(&summary);
            summary = clean;
            data = check.clean_value(&data, &mut removed);
            if !removed.is_empty() {
                self.trace.push(Event { kind: "removed", text: format!("from the answer, addresses the task never met: {}", removed.join(" ")) });
            }
        }
        let o = Outcome { stop, summary, calls: self.calls, data, unsettled: None };
        if !self.talk.helper {
            // The task's permissions end with the task, not with a specialist's piece of it.
            self.grants.retain(|g| g.always);
            self.kept.clear();
        }
        self.phase = Phase::Done(o.clone());
        Step::Done(o)
    }

    // ---- Extensions: one call from the request to its result ----

    fn has_ext(&self) -> bool {
        !self.all_exts().is_empty()
    }

    /// The extensions, wherever they are now: here, or lent to the specialist at work.
    fn all_exts(&self) -> &[Box<dyn Extension>] {
        match &self.child {
            Some(c) if self.exts.is_empty() => c.all_exts(),
            _ => &self.exts,
        }
    }

    /// The addresses met, wherever they are now: here, or lent to the specialist at work.
    fn lent_seen(&self) -> &Seen {
        match &self.child {
            Some(c) if self.exts.is_empty() => c.lent_seen(),
            _ => &self.seen,
        }
    }

    /// The extension that owns this tool.
    fn ext_of(&self, name: &str) -> Option<usize> {
        self.ext_tools.iter().find(|(n, _)| n == name).map(|(_, i)| *i)
    }

    /// The host's own tool: its policy as before. Once extensions are installed, guards and the
    /// data rule can make it ask, or refuse it.
    fn start_host(&mut self, name: String, args: Value) -> Step {
        if self.crowd.hands_over(&name) {
            return self.start_alone(name, args);
        }
        if name == DELEGATE && self.has_ext() {
            let id = self.take_id();
            self.calls += 1;
            let mut call = ToolCall::new(DELEGATE, args);
            call.id = id;
            call.call = id;
            call.agent = self.id;
            call.summary = self.summary_for(DELEGATE, &call.args);
            self.trace.push(Event { kind: "call", text: format!("{} {}", call.name, call.args) });
            return self.start_specialist(call);
        }
        let tool = self.visible().find(|t| t.name == name).expect("checked when read");
        let (risk, summary, sends_out) = (tool.risk, tool.summary_of(&args), tool.sends_out);
        if !self.approved && risk == Risk::Write {
            // A small edit made before a plan: it counts against what is allowed.
            self.small_used += 1;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.calls += 1;
        let mut call = ToolCall { id, name, args, risk, ask: self.cfg.policy.asks(risk), summary, call: id, agent: self.id, judged: None };
        self.trace.push(Event { kind: "call", text: format!("{} {}", call.name, call.args) });
        if self.has_ext() {
            let sends = if sends_out { Sends::Text(call.args.to_string()) } else { Sends::Nothing };
            // A host tool whose arguments go out (a web search) is a send, not typing on a place.
            let effects: &[Effect] = if sends_out { &[Effect::from_risk(risk), Effect::Send] } else { &[Effect::from_risk(risk)] };
            let j = Judgement::new(&call.summary, "app", effects).sends(sends);
            let mut raised = gate::data_rule(&j, &self.marks, &self.rules, false).unwrap_or_else(Verdict::free);
            let mut judged = Judged { extension: "host".into(), tool: call.name.clone(), judgement: j, inspected: Value::Null, verdict: Verdict::free() };
            let ctx = Context { agent: self.id, marks: &self.marks, seen: &self.seen, handed: &self.handed };
            for e in &self.exts {
                raised = raised.strictest(e.guard(&judged, &call.args, &ctx));
            }
            match raised.level {
                Level::Free => {}
                Level::Ask | Level::EveryTime => {
                    call.ask = true;
                    judged.verdict = raised;
                    call.judged = Some(judged);
                }
                Level::HandOver | Level::Refuse => {
                    let text = format!("Not done: {}", raised.why);
                    self.trace.push(Event { kind: "refused", text: text.clone() });
                    self.batch_stop = true;
                    return self.conclude(call, text, Vec::new());
                }
            }
        }
        self.phase = Phase::Tool(call.clone());
        Step::Run(call)
    }

    /// An extension's call: it counts once, however many steps it takes.
    fn start_ext(&mut self, name: String, args: Value, ext: usize) -> Step {
        self.calls += 1;
        let call = self.next_id;
        self.next_id += 1;
        self.trace.push(Event { kind: "call", text: format!("{name} {args}") });
        self.open = Some(Open { call, ext: Some(ext), tool: name, args, judged: None, approved: None, changes: 0, restored: false });
        self.look_or_judge()
    }

    fn look_or_judge(&mut self) -> Step {
        let open = self.open.clone().expect("a call is open");
        let ext = open.ext.expect("an extension's call");
        let p = Proposed { agent: self.id, tool: open.tool.clone(), args: open.args.clone() };
        let ctx = Context { agent: self.id, marks: &self.marks, seen: &self.seen, handed: &self.handed };
        if self.exts[ext].needs_facts(&p, &ctx) {
            let s = Inspect { id: self.take_id(), call: open.call, agent: self.id, tool: open.tool, args: open.args };
            self.phase = Phase::Inspect(s.clone());
            return Step::Inspect(s);
        }
        self.judge_open(Value::Null)
    }

    fn take_id(&mut self) -> u32 {
        self.revision += 1;
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Judges the open call from the facts, and decides: run, ask, hand over or refuse.
    fn judge_open(&mut self, facts: Value) -> Step {
        let mut open = self.open.clone().expect("a call is open");
        let ext = open.ext.expect("an extension's call");
        let p = Proposed { agent: self.id, tool: open.tool.clone(), args: open.args.clone() };
        let ctx = Context { agent: self.id, marks: &self.marks, seen: &self.seen, handed: &self.handed };
        let judgement = self.exts[ext].judge(&p, &facts, &ctx);
        let mut verdict = gate::floor(&judgement, &self.cfg.policy, &self.rules);
        let name = self.exts[ext].info().name;
        // A plugin's arguments always count as sent, whatever it says about them.
        let plugin = name.starts_with(crate::plugin::PLUGIN_PREFIX);
        if let Some(v) = gate::data_rule(&judgement, &self.marks, &self.rules, plugin) {
            verdict = verdict.strictest(v);
        }
        let mut judged = Judged { extension: name, tool: open.tool.clone(), judgement, inspected: facts, verdict: Verdict::free() };
        for e in &self.exts {
            verdict = verdict.strictest(e.guard(&judged, &open.args, &ctx));
        }
        judged.verdict = verdict.clone();
        open.judged = Some(judged.clone());
        self.open = Some(open.clone());
        self.trace.push(Event { kind: "judged", text: format!("{} {:?}: {}", open.tool, verdict.level, verdict.why) });
        if !self.approved && (judged.judgement.effects.is_empty() || !judged.judgement.effects.iter().all(|e| matches!(e, Effect::Look | Effect::Act))) {
            let text = "Not done: make a plan first; before it, only look.".to_owned();
            return self.end_open(text, false);
        }
        // Side by side, only one agent at a time may change a place.
        if let Some(text) = self.crowd.taken(self.id, &judged.judgement) {
            return self.end_open(text, true);
        }
        if verdict.level != Level::Refuse {
            self.crowd.claim(self.id, &judged.judgement);
        }
        let asks = matches!(verdict.level, Level::Ask | Level::EveryTime);
        // A yes kept from before a restore: used up by the first call that is exactly the same.
        if asks {
            if let Some(i) = self.kept.iter().position(|(e, t, j)| *e == judged.extension && *t == judged.tool && gate::same(j, &judged.judgement)) {
                self.kept.remove(i);
                return self.run_open();
            }
        }
        // The same thing asked about again, and different: the kept yes no longer stands.
        self.kept.retain(|(e, _, j)| !(*e == judged.extension && j.title == judged.judgement.title && j.place == judged.judgement.place));
        let kept = open.approved.as_ref().is_some_and(|a| gate::same(a, &judged.judgement));
        if asks && !kept && open.restored {
            if let Some(yes) = open.approved.clone() {
                return self.keep_for_later(yes);
            }
        }
        match verdict.level {
            Level::Free => self.run_open(),
            Level::Ask if gate::permitted(&self.grants, &judged) => self.run_open(),
            Level::Ask | Level::EveryTime if kept => {
                // The yes was for exactly this: it holds once.
                if let Some(o) = self.open.as_mut() {
                    o.approved = None;
                }
                self.run_open()
            }
            Level::Ask | Level::EveryTime => {
                let a = Approval { id: self.take_id(), call: open.call, agent: self.id, offers: gate::offers(verdict.level, &judged.judgement), why: verdict.why, judged };
                self.trace.push(Event { kind: "approve", text: a.judged.judgement.title.clone() });
                self.phase = Phase::Approve(a.clone());
                Step::Approve(a)
            }
            Level::HandOver => {
                let h = HandOver { id: self.take_id(), call: open.call, agent: self.id, judged };
                self.trace.push(Event { kind: "hand_over", text: h.judged.judgement.title.clone() });
                self.phase = Phase::HandOver(h.clone());
                Step::HandOver(h)
            }
            Level::Refuse => {
                let text = format!("Not done: {}", verdict.why);
                self.end_open(text, true)
            }
        }
    }

    /// Counts an extension's call as handed over, once, for [`Context::count`] and [`Context::places`].
    fn note_handed(&mut self, call: &ToolCall) {
        if let Some(j) = &call.judged {
            if !self.handed.iter().any(|h| h.3 == call.call) {
                self.handed.push((j.extension.clone(), j.tool.clone(), j.judgement.place.clone(), call.call));
            }
        }
    }

    /// After a restore the page was not as it was when the person said yes: the yes is kept for one
    /// use, and the model is told to get back to the same thing.
    fn keep_for_later(&mut self, yes: Judgement) -> Step {
        let open = self.open.as_ref().expect("a call is open");
        let ext = open.ext.map(|i| self.exts[i].info().name).unwrap_or_default();
        self.kept.push((ext, open.tool.clone(), yes));
        self.end_open("Not done yet: the page is not as it was when the person said yes. Repeat the steps that lead back to it; the yes holds once, for exactly the same thing.".into(), true)
    }

    /// The open call as a [`ToolCall`], with this step's number.
    fn open_call(&self, id: u32) -> ToolCall {
        let open = self.open.as_ref().expect("a call is open");
        let mut c = ToolCall::new(&open.tool, open.args.clone());
        c.id = id;
        c.agent = self.id;
        c.call = open.call;
        c.risk = self.tools.iter().find(|t| t.name == open.tool).map(|t| t.risk).unwrap_or(Risk::Read);
        c.summary = match open.judged.as_ref().map(|j| j.judgement.title.as_str()) {
            Some(t) if !t.trim().is_empty() => t.to_owned(),
            _ => self.summary_for(&open.tool, &open.args),
        };
        c.judged = open.judged.clone();
        c
    }

    fn run_open(&mut self) -> Step {
        let id = self.take_id();
        let call = self.open_call(id);
        self.note_handed(&call);
        self.phase = Phase::Tool(call.clone());
        Step::Run(call)
    }

    /// The open call ends without running: the model is told why.
    fn end_open(&mut self, text: String, stops_batch: bool) -> Step {
        let call = self.open_call(0);
        self.open = None;
        let result = if text == ToolOutput::declined().text {
            "declined"
        } else if text.starts_with("Not done") {
            "not_done"
        } else {
            "ended"
        };
        self.tool_span(&call, result, None);
        if stops_batch {
            self.batch_stop = true;
        }
        self.trace.push(Event { kind: "result", text: text.clone() });
        self.conclude(call, text, Vec::new())
    }

    /// A note for later tasks, after text from outside was read: the person sees it first.
    fn ask_to_remember(&mut self, args: Value) -> Step {
        let note = args["note"].as_str().unwrap_or("").to_owned();
        let call = self.take_id();
        let j = Judgement::new(&format!("Remember for later tasks: {note}"), "memory", &[Effect::Change]).fact("Note", &note);
        let why = "Text from outside was read in this task, and this note would be read in every later task.".to_owned();
        let judged = Judged { extension: "microagent".into(), tool: REMEMBER.into(), judgement: j, inspected: Value::Null, verdict: Verdict::new(Level::EveryTime, &why) };
        self.open = Some(Open { call, ext: None, tool: REMEMBER.into(), args, judged: Some(judged.clone()), approved: None, changes: 0, restored: false });
        let a = Approval { id: self.take_id(), call, agent: self.id, judged, why, offers: vec![Answer::Once, Answer::No] };
        self.phase = Phase::Approve(a.clone());
        Step::Approve(a)
    }

    /// Marks, addresses and the extension's own look at a result, before the model sees it.
    fn take_in(&mut self, call: &ToolCall, out: ToolOutput) -> ToolOutput {
        if !self.has_ext() {
            return out;
        }
        let ext = self.ext_of(&call.name);
        let mut out = match ext {
            Some(i) if call.from_extension() => self.exts[i].absorb(call, out),
            _ => out,
        };
        let reads = self.tools.iter().find(|t| t.name == call.name).and_then(|t| t.reads.clone());
        let marks = out.marks.clone().or(reads).unwrap_or_else(Marks::both);
        let place = call.judged.as_ref().map(|j| j.judgement.place.clone()).unwrap_or_default();
        for a in std::mem::take(&mut out.addresses) {
            if call.from_extension() {
                self.seen.saw_at(&a, &place);
            } else {
                self.seen.give(&a);
            }
        }
        self.marks.add(&marks);
        for e in &mut self.exts {
            e.saw(&out.text, &marks);
        }
        if call.from_extension() {
            let looked = call.judged.as_ref().is_some_and(|j| j.judgement.only_looks());
            if !looked {
                self.batch_stop = true;
            }
            self.open = None;
        }
        out
    }

    /// The facts for a [`Step::Inspect`], or why the host could not look.
    pub fn facts(&mut self, id: u32, facts: Result<Value, String>) -> Result<Step, AgentError> {
        if let Some(i) = self.crowd.member_with(id) {
            return self.deliver(i, |a| a.facts(id, facts));
        }
        if let Some(c) = self.child.as_mut() {
            let r = c.facts(id, facts);
            return r.map(|st| self.after_child(st));
        }
        let Phase::Inspect(s) = &self.phase else {
            return Err(AgentError::WrongStep);
        };
        if s.id != id {
            return Err(AgentError::WrongCall);
        }
        Ok(match facts {
            Ok(v) => self.judge_open(v),
            Err(why) => match self.open.as_ref().filter(|o| o.restored).and_then(|o| o.approved.clone()) {
                Some(yes) => self.keep_for_later(yes),
                None => self.end_open(format!("Not done: the app could not look ({why})."), false),
            },
        })
    }

    /// The person's answer to a [`Step::Approve`]. Only an answer the step offered is taken.
    pub fn decide(&mut self, id: u32, answer: Answer) -> Result<Step, AgentError> {
        if let Some(i) = self.crowd_asking(id)? {
            return self.deliver(i, |a| a.decide(id, answer));
        }
        if let Some(c) = self.child.as_mut() {
            let r = c.decide(id, answer);
            return r.map(|st| self.after_child(st));
        }
        let Phase::Approve(a) = self.phase.clone() else {
            return Err(AgentError::WrongStep);
        };
        if a.id != id {
            return Err(AgentError::WrongCall);
        }
        if !a.offers.contains(&answer) {
            return Err(AgentError::NotOffered(answer));
        }
        self.trace.push(Event { kind: "answer", text: answer.name().into() });
        let remember = self.open.as_ref().is_some_and(|o| o.ext.is_none());
        if answer == Answer::No {
            if let Some(o) = self.open.as_mut() {
                o.approved = None;
            }
            self.kept.clear();
            let text = ToolOutput::declined().text;
            return Ok(self.end_open(text, true));
        }
        if remember {
            let open = self.open.take().expect("a call is open");
            let note = open.args["note"].as_str().unwrap_or("").to_owned();
            self.trace.push(Event { kind: "note", text: note.clone() });
            self.memory.push(note.clone());
            self.new_notes.push(note);
            self.push_model(json!({"tool": REMEMBER, "args": open.args}).to_string());
            self.turns.push(told("Noted. It will be remembered for future tasks.".into()));
            return Ok(self.ask());
        }
        if matches!(answer, Answer::Task | Answer::Always) && !a.judged.judgement.place.is_empty() {
            let j = &a.judged;
            self.grants.push(Grant::new(&j.extension, &j.judgement.place, &j.judgement.acting(), answer == Answer::Always));
        }
        let restored = match self.open.as_mut() {
            Some(o) => {
                o.approved = Some(a.judged.judgement.clone());
                o.restored
            }
            None => false,
        };
        if restored {
            // The page may be gone since the question was asked: look again before acting.
            return Ok(self.look_or_judge());
        }
        Ok(self.run_open())
    }

    /// What became of a [`Step::HandOver`].
    pub fn handed(&mut self, id: u32, ended: Ended) -> Result<Step, AgentError> {
        if let Some(i) = self.crowd_asking(id)? {
            return self.deliver(i, |a| a.handed(id, ended));
        }
        if let Some(c) = self.child.as_mut() {
            let r = c.handed(id, ended);
            return r.map(|st| self.after_child(st));
        }
        let Phase::HandOver(h) = self.phase.clone() else {
            return Err(AgentError::WrongStep);
        };
        if h.id != id {
            return Err(AgentError::WrongCall);
        }
        if !self.handed.iter().any(|x| x.3 == h.call) {
            self.handed.push((h.judged.extension.clone(), h.judged.tool.clone(), h.judged.judgement.place.clone(), h.call));
        }
        let title = &h.judged.judgement.title;
        let text = match ended {
            Ended::Done => format!("The person did this themselves: {title}. Look before going on."),
            Ended::NotDone => format!("The person did not do this: {title}."),
            Ended::Unknown => format!("It is not known whether this happened: {title}. Look before going on."),
        };
        Ok(self.end_open(text, true))
    }

    /// The thing a [`Step::Run`] was for has changed since it was judged, as the driver found just
    /// before acting: it is judged again. A yes holds only if the judgement is the same.
    pub fn changed(&mut self, id: u32) -> Result<Step, AgentError> {
        if let Some(i) = self.crowd.member_with(id) {
            return self.deliver(i, |a| a.changed(id));
        }
        if let Some(c) = self.child.as_mut() {
            let r = c.changed(id);
            return r.map(|st| self.after_child(st));
        }
        let Phase::Tool(c) = &self.phase else {
            return Err(AgentError::WrongStep);
        };
        if c.id != id {
            return Err(AgentError::WrongCall);
        }
        if !c.from_extension() || self.open.is_none() {
            return Err(AgentError::WrongStep);
        }
        let changes = {
            let o = self.open.as_mut().expect("a call is open");
            o.changes += 1;
            o.changes
        };
        self.trace.push(Event { kind: "changed", text: format!("{changes}") });
        if changes >= 3 {
            return Ok(self.end_open("Not done: what it was for kept changing. Look again.".into(), true));
        }
        Ok(self.look_or_judge())
    }

    /// What became of a call when the host cannot give its result: the call in a [`Step::Check`]
    /// or an extension's [`Step::Run`], or the one in [`Outcome::unsettled`] after the task ended.
    pub fn settle(&mut self, id: u32, ended: Ended) -> Result<Step, AgentError> {
        if let Some(i) = self.crowd.member_with(id) {
            return self.deliver(i, |a| a.settle(id, ended));
        }
        if let Some(c) = self.child.as_mut() {
            let r = c.settle(id, ended);
            return r.map(|st| self.after_child(st));
        }
        if let Phase::Tool(c) | Phase::Check(c) = self.phase.clone() {
            if c.id != id {
                return Err(AgentError::WrongCall);
            }
            if matches!(self.phase, Phase::Tool(_)) && !c.from_extension() {
                return Err(AgentError::WrongStep);
            }
            let text = match ended {
                Ended::Done => format!("It was done: {}.", c.summary),
                Ended::NotDone => format!("Not done: {}.", c.summary),
                Ended::Unknown => format!("It is not known whether this happened: {}. Look before doing it again.", c.summary),
            };
            self.open = None;
            self.batch_stop = true;
            self.trace.push(Event { kind: "result", text: text.clone() });
            return Ok(self.conclude(c, text, Vec::new()));
        }
        let c = match self.unsettled.as_ref() {
            Some(c) if c.id == id => self.unsettled.take().expect("checked"),
            _ => match self.crowd.unsettled.iter().position(|c| c.id == id) {
                Some(i) => self.crowd.unsettled.remove(i),
                None if self.unsettled.is_none() => return Err(AgentError::WrongStep),
                None => return Err(AgentError::WrongCall),
            },
        };
        let text = match ended {
            Ended::Done => format!("The last task was stopped while this was under way; it did happen: {}.", c.summary),
            Ended::NotDone => format!("The last task was stopped while this was under way; it did not happen: {}.", c.summary),
            Ended::Unknown => format!("The last task was stopped while this was under way, so it may or may not have happened: {}. Check before doing it again.", c.summary),
        };
        self.turns.push(told(text));
        self.revision += 1;
        if self.unsettled.is_none() && !self.crowd.unsettled.is_empty() {
            // The next of several calls stopped under way.
            self.unsettled = Some(self.crowd.unsettled.remove(0));
        }
        if let Phase::Done(o) = &mut self.phase {
            o.unsettled = self.unsettled.clone();
        }
        Ok(self.resume())
    }

    /// The careful answer to a step this host does not know: never runs anything, never means yes.
    pub fn unsupported(&mut self) -> Step {
        if let Some(i) = self.crowd.member_now() {
            return self.pass(i, |a| a.unsupported());
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.unsupported();
            return self.after_child(st);
        }
        match self.phase.clone() {
            Phase::Model => self.fail("the app cannot reach the model"),
            Phase::Summarize(_) => self.summary_failed(),
            Phase::PlanApproval => self.approve_plan(false),
            Phase::Question(_) => self.answer("The person cannot be asked right now. Carry on with your best judgement, or finish and say what is unclear."),
            Phase::Approve(a) => self.decide(a.id, Answer::No).unwrap_or_else(|_| self.resume()),
            Phase::Inspect(s) => self.facts(s.id, Err("this app cannot look".into())).unwrap_or_else(|_| self.resume()),
            Phase::HandOver(h) => self.handed(h.id, Ended::NotDone).unwrap_or_else(|_| self.resume()),
            Phase::Tool(c) if c.from_extension() => self.settle(c.id, Ended::NotDone).unwrap_or_else(|_| self.resume()),
            Phase::Tool(c) => self.result(c.id, ToolOutput::error("this app cannot run it")),
            Phase::Check(c) => self.settle(c.id, Ended::Unknown).unwrap_or_else(|_| self.resume()),
            Phase::Idle | Phase::Done(_) | Phase::Waiting => self.resume(),
        }
    }

    /// A number that goes up with every step. Keep the newest one a host has saved, and pass it to
    /// [`Agent::open`], which refuses anything older.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Raises or lowers the call limit of a task in progress.
    pub fn set_max_calls(&mut self, n: u32) {
        self.cfg.max_calls = n;
    }

    /// The permissions held now: those for this task, and those that last (`always`), which the
    /// host stores and passes back in.
    pub fn grants(&self) -> &[Grant] {
        &self.grants
    }

    /// Takes a permission back.
    pub fn revoke(&mut self, grant: &Grant) {
        self.revision += 1;
        self.grants.retain(|g| g != grant);
    }

    fn bad_reply(&mut self, why: &str) -> Step {
        self.bad += 1;
        self.trace.push(Event { kind: "retry", text: why.to_owned() });
        if self.bad > self.cfg.bad_reply_limit {
            return self.finish(Stop::Failed(format!("the model kept giving replies that could not be used ({why})")), String::new());
        }
        let again = self.protocol.try_again().to_owned();
        self.turns.push(told(format!("Your reply could not be used: {why}. {again}")));
        self.ask()
    }

    /// No calls are left. With [`Config::reserve`], the model gets one last reply to say what it has;
    /// otherwise the task ends here, as it always did.
    fn at_call_limit(&mut self, raw: &str) -> Step {
        if self.cfg.reserve && self.talk.last.is_none() {
            self.push_model(raw.trim().to_owned());
            self.turns.push(told("Not done: no calls are left.".into()));
            return self.last_reply(Stop::CallLimit);
        }
        self.finish(Stop::CallLimit, String::new())
    }

    /// The reply kept in reserve: the model is told the limit is reached and asked for its answer.
    fn last_reply(&mut self, stop: Stop) -> Step {
        let what = match &stop {
            Stop::Limit(what) => format!("the {what} limit"),
            _ => "the limit of tool calls".to_owned(),
        };
        self.trace.push(Event { kind: "limit", text: format!("{what} reached; one last reply") });
        self.turns.push(told(format!("You have reached {what} for this task. Call no more tools. Reply now with your final answer: what was done, what was found, and what is left to do.")));
        self.talk.last = Some(stop);
        self.phase = Phase::Model;
        Step::Ask(self.request())
    }

    /// Which limit in tokens or money the task has reached, if any.
    fn over(&self) -> Option<Stop> {
        if self.cfg.token_limit > 0 && self.talk.spent.total() >= self.cfg.token_limit {
            return Some(Stop::Limit("token".into()));
        }
        if self.cfg.cost_limit > 0.0 && self.talk.cost >= self.cfg.cost_limit {
            return Some(Stop::Limit("cost".into()));
        }
        None
    }

    /// Whether the task is near one of its limits: four fifths of its tokens or money, or one call
    /// left.
    fn near(&self) -> bool {
        (self.cfg.token_limit > 0 && self.talk.spent.total() * 5 >= self.cfg.token_limit * 4)
            || (self.cfg.cost_limit > 0.0 && self.talk.cost * 5.0 >= self.cfg.cost_limit * 4.0)
            || self.calls + 1 >= self.cfg.max_calls
    }

    /// Something the person says while the agent works: "use the blue one", "skip the last step".
    /// It goes into the next request to the model, after whatever is under way now, which is not
    /// stopped. If a specialist is at work, it goes to the specialist. Returns false when the task
    /// is over (in a conversation, use [`Agent::say`]) or the text is empty.
    pub fn steer(&mut self, text: &str) -> bool {
        if let Some(c) = self.child.as_mut() {
            return c.steer(text);
        }
        let text = text.trim();
        if text.is_empty() || matches!(self.phase, Phase::Done(_) | Phase::Idle) {
            return false;
        }
        self.revision += 1;
        self.trace.push(Event { kind: "say", text: text.to_owned() });
        if self.has_ext() {
            // The person's words: what they name counts as given by them, as with a new message.
            for a in addresses_in(text) {
                self.seen.give(&a);
            }
            for e in &mut self.exts {
                e.saw(text, &Marks::none());
            }
        }
        self.talk.news.push(text.to_owned());
        // Every agent at work beside the lead hears it too.
        for m in &mut self.crowd.members {
            m.agent.talk.news.push(text.to_owned());
        }
        true
    }

    /// Counts what a request cost against the task's limits: [`Agent::reply_with`] does it for the
    /// replies it is given; call it for other requests, such as summaries.
    pub fn count(&mut self, usage: Usage) {
        self.talk.spent.add(usage);
        let p = self.cfg.price;
        let fresh = usage.input.saturating_sub(usage.cached) as f64;
        self.talk.cost += (fresh * p.input + usage.cached as f64 * p.cached + usage.output as f64 * p.output) / 1_000_000.0;
    }

    /// What this task has used so far: tokens, as the provider reported them, and money, by
    /// [`Config::price`]. A conversation starts again at each message from the person.
    pub fn spent(&self) -> (Usage, f64) {
        (self.talk.spent, self.talk.cost)
    }

    fn act(&mut self, action: Action, raw: &str) -> Step {
        if let Some(stop) = self.talk.last.take() {
            // The last reply: its answer ends the task, at the limit. Anything else ends it without one.
            return match action {
                Action::Final(summary, data) => {
                    self.trace.push(Event { kind: "final", text: summary.clone() });
                    self.final_data = data;
                    self.finish(stop, summary)
                }
                _ => self.finish(stop, String::new()),
            };
        }
        match action {
            Action::Plan(steps, places) => {
                let steps: Vec<String> = steps.iter().map(|s| self.unveiled(s)).collect();
                if !self.cfg.require_plan && self.plan.is_empty() {
                    // Plans are optional here: note it and carry on without asking.
                    self.trace.push(Event { kind: "plan", text: steps.join(" | ") });
                    self.plan = steps;
                    if self.cfg.chat {
                        self.push_model(raw.trim().to_owned());
                        self.turns.push(told("The plan is noted. Carry on.".into()));
                    }
                    return self.ask();
                }
                if self.approved || !self.plan.is_empty() {
                    self.push_model(raw.trim().to_owned());
                    self.turns.push(told("A plan was already approved. Reply with a tool call or the final.".into()));
                    return self.ask();
                }
                if steps.len() > self.cfg.max_plan_steps {
                    return self.bad_reply(&format!("a plan has at most {} steps", self.cfg.max_plan_steps));
                }
                self.trace.push(Event { kind: "plan", text: steps.join(" | ") });
                self.plan = steps.clone();
                self.offer_plan_grants(&places);
                if self.cfg.chat {
                    self.push_model(raw.trim().to_owned());
                }
                self.phase = Phase::PlanApproval;
                Step::Plan(steps)
            }
            Action::Tool { name, args } if name == FIND_TOOL => {
                // Answered by the agent itself: it only shows descriptions, and does not count.
                let query = args["query"].as_str().unwrap_or("").trim().to_owned();
                let hidden: Vec<&Tool> = self.known().filter(|t| self.hidden(t)).collect();
                let best = crate::tool_search::best(&hidden, &query);
                let reply = if best.is_empty() {
                    let names: Vec<&str> = hidden.iter().map(|t| t.name.as_str()).collect();
                    format!("No tool fits \"{query}\". The tools not yet in your list: {}.", if names.is_empty() { "none".to_owned() } else { names.join(", ") })
                } else {
                    let mut r = format!("Found {}; they are in your list now and can be called:", best.len());
                    for t in &best {
                        r.push('\n');
                        r.push_str(&if self.ext_of(&t.name).is_some() { t.describe_with(None) } else { t.describe() });
                    }
                    r
                };
                let names: Vec<String> = best.iter().map(|t| t.name.clone()).collect();
                self.trace.push(Event { kind: "found", text: format!("{query}: {}", names.join(", ")) });
                self.found.extend(names);
                self.push_model(raw.trim().to_owned());
                self.turns.push(told(reply));
                self.ask()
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
                    self.push_model(raw.trim().to_owned());
                    self.turns.push(told(reply));
                    return self.ask();
                }
                if name == ASK_USER {
                    // Not a call to run, and it does not count against the limit: the person answers.
                    let q = self.unveiled(args["question"].as_str().unwrap_or("").trim());
                    self.trace.push(Event { kind: "question", text: q.clone() });
                    self.pending_raw = raw.trim().to_owned();
                    self.phase = Phase::Question(q.clone());
                    return Step::Question(q);
                }
                if name == REMEMBER && self.has_ext() && self.marks.outside {
                    // A page could plant a note in every later task: the person sees it first.
                    return self.ask_to_remember(args);
                }
                if name == REMEMBER {
                    // Kept by the agent itself: no call to run, and it does not count against the limit.
                    let note = args["note"].as_str().unwrap_or("").to_owned();
                    self.trace.push(Event { kind: "note", text: note.clone() });
                    self.memory.push(note.clone());
                    self.new_notes.push(note);
                    self.push_model(raw.trim().to_owned());
                    self.turns.push(told("Noted. It will be remembered for future tasks.".into()));
                    return self.ask();
                }
                if self.calls >= self.cfg.max_calls {
                    return self.at_call_limit(raw);
                }
                match self.ext_of(&name) {
                    Some(i) => self.start_ext(name, args, i),
                    None => self.start_host(name, args),
                }
            }
            Action::Batch(calls) => {
                // Before the plan a batch may only look.
                if !self.approved && !calls.iter().all(|(name, _)| self.may_look(name)) {
                    return self.bad_reply("make a plan first");
                }
                if self.calls >= self.cfg.max_calls {
                    return self.at_call_limit(raw);
                }
                if self.has_ext() || self.crowd.on() {
                    // Each call is judged when its turn comes; delegations may start side by side.
                    self.batch_reply = raw.trim().to_owned();
                    self.batch_stop = false;
                    self.rest = calls;
                    return self.next_in_batch();
                }
                // As many as the call limit still allows; the model sees which ones ran.
                let room = (self.cfg.max_calls - self.calls) as usize;
                let mut made: Vec<ToolCall> = Vec::new();
                for (name, args) in calls.into_iter().take(room) {
                    let tool = self.visible().find(|t| t.name == name).expect("checked when read");
                    let (risk, summary) = (tool.risk, tool.summary_of(&args));
                    let call = ToolCall { id: self.next_id, name, args, risk, ask: self.cfg.policy.asks(risk), summary, call: self.next_id, agent: self.id, judged: None };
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
                    self.push_model(raw.trim().to_owned());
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
                    self.push_model(raw.trim().to_owned());
                }
                self.final_data = data;
                self.finish(Stop::Done, summary)
            }
        }
    }

    // ------------------------------------------------------------ reading the model

    // ------------------------------------------------------------ what the model is told

    fn request(&self) -> ModelRequest {
        let (prompt, pictures) = self.prompt();
        let (messages, stable) = self.messages();
        let tools = if self.protocol.native() { self.protocol.tools(&self.form()) } else { Vec::new() };
        let job = self.job();
        self.veiled(ModelRequest { system: self.system(), prompt, max_tokens: self.cfg.max_tokens, attachments: self.attachments.clone(), pictures, messages, stable, tools, cuts: self.talk.cuts, job, attempt: self.talk.attempt })
    }

    /// The messages' state, in a snapshot only when there is some, so older snapshots stay the same.
    fn save_talk(&self, v: &mut Value) {
        let t = &self.talk;
        if t.from > 0 || !t.cut_note.is_empty() || t.native.is_some() || t.ids > 0 || t.cuts > 0 || t.shrunk || t.room_chars.is_some() || t.room_tokens.is_some() || t.spent != Usage::default() || t.warned || t.last.is_some() || t.attempt > 0 || t.helper || !t.news.is_empty() {
            v["talk"] = json!({"from": t.from, "note": t.cut_note, "native": t.native.as_ref().map(Native::to_json), "ids": t.ids, "cuts": t.cuts, "shrunk": t.shrunk, "room_chars": t.room_chars, "room_tokens": t.room_tokens,
                "spent": [t.spent.input, t.spent.cached, t.spent.output], "cost": t.cost, "warned": t.warned, "last": t.last.as_ref().map(Stop::label), "attempt": t.attempt, "helper": t.helper, "news": t.news});
        }
    }

    fn load_talk(&mut self, t: &Value) {
        self.talk.from = (t["from"].as_u64().unwrap_or(0) as usize).min(self.turns.len());
        self.talk.cut_note = t["note"].as_str().unwrap_or("").to_owned();
        self.talk.native = Native::from_json(&t["native"]);
        self.talk.ids = t["ids"].as_u64().unwrap_or(0) as u32;
        self.talk.cuts = t["cuts"].as_u64().unwrap_or(0) as u32;
        self.talk.shrunk = t["shrunk"].as_bool().unwrap_or(false);
        self.talk.room_chars = t["room_chars"].as_u64().map(|n| n as usize);
        self.talk.room_tokens = t["room_tokens"].as_u64().map(|n| n as usize);
        let n = |i: usize| t["spent"][i].as_u64().unwrap_or(0);
        self.talk.spent = Usage { input: n(0), cached: n(1), output: n(2) };
        self.talk.cost = t["cost"].as_f64().unwrap_or(0.0);
        self.talk.warned = t["warned"].as_bool().unwrap_or(false);
        self.talk.attempt = t["attempt"].as_u64().unwrap_or(0) as u32;
        self.talk.helper = t["helper"].as_bool().unwrap_or(false);
        self.talk.news = t["news"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)).collect();
        self.talk.last = t["last"].as_str().map(|l| match l.strip_prefix("stopped at the ").and_then(|l| l.strip_suffix(" limit")) {
            Some("call") | None => Stop::CallLimit,
            Some(what) => Stop::Limit(what.to_owned()),
        });
    }

    /// What the next request to the model is for.
    fn job(&self) -> Job {
        if self.talk.helper {
            Job::Helper
        } else if self.cfg.require_plan && !self.approved {
            Job::Plan
        } else {
            Job::Work
        }
    }

    fn model_span(&mut self, result: &'static str, usage: Option<Usage>, ms: Option<u64>) {
        let job = if matches!(self.phase, Phase::Summarize(_)) { Job::Summary } else { self.job() };
        self.spans.push(Span { kind: "model", helper: self.talk.helper, job: Some(job), attempt: self.talk.attempt, ms, usage, result, ..Span::default() });
    }

    fn tool_span(&mut self, call: &ToolCall, result: &'static str, ms: Option<u64>) {
        let verdict = match &call.judged {
            Some(j) => match j.verdict.level {
                Level::Free => "free",
                Level::Ask => "ask",
                Level::EveryTime => "every_time",
                Level::HandOver => "hand_over",
                Level::Refuse => "refuse",
            },
            None if call.ask => "ask",
            None => "free",
        };
        self.spans.push(Span { kind: "tool", helper: self.talk.helper, tool: call.name.clone(), ms, verdict, result, ..Span::default() });
    }

    /// The trace as data: one [`Span`] for each request to the model and each tool call, with its
    /// time, tokens, cached tokens, verdict and result. It holds no secrets: no arguments, no
    /// results, no words of the model or the provider. Not kept in a snapshot; [`crate::run`] gives
    /// each to [`crate::Host::span`].
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// The approved plan in words, after a first line.
    fn plan_text(&self, first: &str) -> String {
        let mut s = first.to_owned();
        for (i, p) in self.plan.iter().enumerate() {
            s.push_str(&format!("\n{}. {p}", i + 1));
        }
        s
    }

    /// Lets History decide whether the messages' history is cut now.
    fn recut(&mut self) {
        let room = self.room_tokens();
        let sizes: Vec<usize> = self.turns.iter().map(|t| self.turn_tokens(t, room / 2)).collect();
        let start = self.history.start(&sizes, self.talk.from, room);
        self.move_start(start);
    }

    /// Moves the start of the messages' history forward to `start`, past a result, so it is never
    /// shown without its call. A move is a planned cut.
    fn move_start(&mut self, start: usize) {
        let mut start = start.clamp(self.talk.from, self.turns.len());
        if start == self.talk.from {
            return;
        }
        // A result right after a call, or after another result of the same reply, goes with it.
        while start < self.turns.len() && matches!(self.turns[start], Turn::Result(..)) && matches!(self.turns[start - 1], Turn::Model(..) | Turn::Result(..)) {
            start += 1;
        }
        self.cut_at(start);
    }

    /// A turn's size in tokens, as the messages show it, with results cut at `clip`.
    fn turn_tokens(&self, t: &Turn, clip: usize) -> usize {
        match t {
            Turn::Model(_, Some(n)) => estimate_tokens(&n.text) + estimate_tokens(&calls_json(&n.calls)) + 8,
            Turn::Model(m, None) | Turn::Person(m) | Turn::Aside(m) => estimate_tokens(m) + 4,
            Turn::Result(r, pics) => estimate_tokens(r).min(clip) + 8 + pics.iter().filter(|p| !p.file.data.is_empty()).count() * PICTURE_TOKENS,
        }
    }

    /// The tokens of what comes before the history in the messages: instructions, tools, task.
    fn fixed_tokens(&self) -> usize {
        let tools = if self.protocol.native() { self.protocol.tools(&self.form()).iter().map(|t| estimate_tokens(&t.to_string())).sum() } else { 0 };
        estimate_tokens(&self.system()) + estimate_tokens(&self.head()) + self.attachments.len() * PICTURE_TOKENS + tools
    }

    /// How many tokens the messages' history may use: what the model's context leaves when it is
    /// known ([`Config::context_tokens`]), else a third of [`Config::history_chars`]; less after
    /// the model said a request was too long.
    fn room_tokens(&self) -> usize {
        let base = if self.cfg.context_tokens > 0 {
            (self.cfg.context_tokens as usize * 9 / 10).saturating_sub(self.cfg.max_tokens as usize + self.fixed_tokens()).max(MIN_ROOM_TOKENS)
        } else {
            (self.cfg.history_chars / 3).max(MIN_ROOM_TOKENS)
        };
        self.talk.room_tokens.map_or(base, |r| base.min(r))
    }

    /// The model said the request was too long: what is kept is cut, by what the error says or by
    /// half, for the old prompt and the messages both. Long results are cut too.
    fn shrink(&mut self, limit: u64, used: u64) {
        let ratio = if limit > 0 && used > limit { (limit.saturating_sub(self.cfg.max_tokens as u64) as f64 / used as f64 * 0.85).clamp(0.1, 0.9) } else { 0.5 };
        let req = self.request();
        // The old prompt, in characters.
        let total = req.system.len() + req.prompt.len();
        let from = self.window_start();
        let view: usize = self.turns[from..].iter().map(Agent::len_of).sum();
        let cut = total - (total as f64 * ratio) as usize;
        let room = view.saturating_sub(cut).max(MIN_ROOM_CHARS);
        self.talk.room_chars = Some(self.talk.room_chars.map_or(room, |r| r.min(room)));
        // The messages, in tokens.
        if self.cfg.messages {
            let size = |m: &Message| -> usize { m.content.iter().map(|b| match b { Block::Text(t) => estimate_tokens(t), Block::File(_) => PICTURE_TOKENS, Block::Call(c) => estimate_tokens(&c.args.to_string()) + 8 }).sum::<usize>() + 4 };
            let tools: usize = req.tools.iter().map(|t| estimate_tokens(&t.to_string())).sum();
            let all: usize = req.messages.iter().map(size).sum::<usize>() + tools;
            let fixed: usize = req.messages.iter().take(req.stable).map(size).sum::<usize>() + tools;
            let cut = all - (all as f64 * ratio) as usize;
            let room = (all - fixed).saturating_sub(cut).max(MIN_ROOM_TOKENS);
            self.talk.room_tokens = Some(self.talk.room_tokens.map_or(room, |r| r.min(room)));
            let clip = self.room_tokens() / 2;
            let sizes: Vec<usize> = self.turns.iter().map(|t| self.turn_tokens(t, clip)).collect();
            let start = self.history.shrink(&sizes, self.talk.from, room);
            // A cut even if the start stays: long results are cut shorter now.
            let start = start.clamp(self.talk.from, self.turns.len());
            self.move_start(start);
            if self.talk.from == start {
                let from = self.talk.from;
                self.cut_at(from);
            }
        }
    }

    /// The model call failed: the provider's error, or the network. When the provider said the
    /// request was too long for the model, the history is shrunk and the same step is asked again,
    /// once. Otherwise the task ends, as with [`Agent::fail`]. [`crate::run`] calls this for you.
    pub fn model_failed(&mut self, why: &str) -> Step {
        if let Some(i) = self.crowd.member_now() {
            return self.pass(i, |a| a.model_failed(why));
        }
        if let Some(c) = self.child.as_mut() {
            let st = c.model_failed(why);
            return self.after_child(st);
        }
        self.revision += 1;
        match self.phase {
            Phase::Model => {}
            Phase::Summarize(_) => return self.summary_failed(),
            _ => return self.resume(),
        }
        self.model_span(if too_long(why).is_some() { "too_long" } else { "failed" }, None, None);
        if let Some((limit, used)) = too_long(why) {
            if !self.talk.shrunk {
                self.talk.shrunk = true;
                self.shrink(limit, used);
                self.trace.push(Event { kind: "retry", text: "the request was too long for the model; asking again with less".into() });
                return self.ask();
            }
        }
        if self.talk.attempt < self.cfg.retries {
            self.talk.attempt += 1;
            // The provider's words may hold anything: the trace says only what happens.
            self.trace.push(Event { kind: "retry", text: format!("the model call failed; asking again (attempt {})", self.talk.attempt + 1) });
            self.phase = Phase::Model;
            return Step::Ask(self.request());
        }
        self.finish(Stop::Failed(why.to_owned()), String::new())
    }

    /// Sets what is kept, cut or summarised of the conversation the messages show: [`Chunks`]
    /// (the default) or [`crate::Window`], or your own. Not kept in a snapshot: set it again on a
    /// restored agent.
    pub fn with_history(mut self, history: impl History + 'static) -> Agent {
        self.history = Arc::new(history);
        self
    }

    /// The messages start at turn `from` now: what stands for the turns before it is fixed here,
    /// and stays the same until the next cut.
    fn cut_at(&mut self, from: usize) {
        let dropped = from > 0 || self.talk.from > 0 || !self.talk.cut_note.is_empty();
        self.cut_after_drop(from, dropped);
    }

    /// Like [`Agent::cut_at`], saying whether turns were dropped from the front.
    fn cut_after_drop(&mut self, from: usize, dropped: bool) {
        let from = from.min(self.turns.len());
        let chat = self.cfg.chat;
        let mut note = String::new();
        if !self.summary.is_empty() {
            note = format!("Summary of the earlier {}:\n{}", if chat { "conversation" } else { "steps" }, self.summary);
        } else if dropped {
            note = (if chat { "(earlier part of the conversation left out)" } else { "(earlier steps left out)" }).to_owned();
        }
        let shown = |t: &Turn| matches!(t, Turn::Aside(a) if a.starts_with("The person approved the plan."));
        if !chat && self.approved && !self.plan.is_empty() && !self.turns[from..].iter().any(shown) {
            note.push_str(&self.plan_text("\n\nThe approved plan:"));
        }
        if chat && !self.turns[from..].iter().any(|t| matches!(t, Turn::Person(_))) && !self.task.is_empty() {
            note.push_str(&format!("\n\nThe person's latest message, from before the steps below: {}", self.task));
        }
        self.talk.from = from;
        self.talk.cut_note = note.trim().to_owned();
        self.talk.cuts += 1;
    }

    /// The fixed part of the messages after the instructions: the task, the context and the notes
    /// (in a conversation, the notes only: the context goes with each message from the person).
    fn head(&self) -> String {
        let mut s = if self.cfg.chat { String::new() } else { format!("Task: {}\n", self.task) };
        if !self.cfg.chat && !self.context.is_empty() {
            s.push('\n');
            s.push_str(&self.context);
            s.push('\n');
        }
        // The notes from before this agent only: one kept during it is already in the history, and
        // the beginning must not change.
        let before = &self.memory[..self.memory.len() - self.new_notes.len().min(self.memory.len())];
        if !before.is_empty() {
            s.push_str("\nRemembered from before (use it where it matters):\n");
            let from = before.len().saturating_sub(MAX_NOTES_SHOWN);
            for n in &before[from..] {
                s.push_str(&format!("- {}\n", n.chars().take(MAX_NOTE_CHARS).collect::<String>()));
            }
        }
        s.trim().to_owned()
    }

    /// The request as real messages, and how many of them are the stable part. Each picture still
    /// carried is shown; the line that names it never changes.
    fn messages(&self) -> (Vec<Message>, usize) {
        if !self.cfg.messages {
            return (Vec::new(), 0);
        }
        let mut out = vec![Message::new(Role::System, self.system())];
        let head = self.head();
        if !head.is_empty() || !self.attachments.is_empty() {
            let mut m = Message::new(Role::User, if head.is_empty() { "Files that go with the task:".to_owned() } else { head });
            m.content.extend(self.attachments.iter().cloned().map(Block::File));
            out.push(m);
        }
        let stable = out.len();
        if !self.talk.cut_note.is_empty() {
            out.push(Message::new(Role::User, self.talk.cut_note.clone()));
        }
        // The ids of a native reply's calls whose results have not come yet.
        let mut owed: Vec<String> = Vec::new();
        let clip = self.room_tokens() / 2;
        for t in self.turns.iter().skip(self.talk.from) {
            if !matches!(t, Turn::Result(..)) {
                for id in owed.drain(..) {
                    out.push(Message { call_id: id, ..Message::new(Role::Tool, "Not done.") });
                }
            }
            out.push(match t {
                Turn::Model(_, Some(n)) => {
                    let mut content: Vec<Block> = Vec::new();
                    if !n.text.trim().is_empty() {
                        content.push(Block::Text(n.text.clone()));
                    }
                    content.extend(n.calls.iter().cloned().map(Block::Call));
                    owed = n.calls.iter().map(|c| c.id.clone()).collect();
                    Message { raw: n.raw.clone(), from: n.from.clone(), ..Message::with(Role::Assistant, content) }
                }
                Turn::Model(m, None) => Message::new(Role::Assistant, m.clone()),
                Turn::Person(m) | Turn::Aside(m) => Message::new(Role::User, m.clone()),
                Turn::Result(r, pics) => {
                    let native = !owed.is_empty();
                    let r = &*clipped(r, clip_at(r, clip, estimate_tokens));
                    let mut content = Vec::new();
                    let mut s = String::from(if native { "" } else { "Result: " });
                    let mut at = 0;
                    for p in pics {
                        let to = place(r, p.at, at);
                        s.push_str(&r[at..to]);
                        at = to;
                        s.push_str(&picture_line(&p.file.name, true));
                        if !p.file.data.is_empty() {
                            content.push(Block::Text(std::mem::take(&mut s)));
                            content.push(Block::File(p.file.clone()));
                        }
                    }
                    s.push_str(&r[at..]);
                    if !s.is_empty() {
                        content.push(Block::Text(s));
                    }
                    if native {
                        Message { call_id: owed.remove(0), ..Message::with(Role::Tool, content) }
                    } else {
                        Message::with(Role::User, content)
                    }
                }
            });
        }
        for id in owed {
            out.push(Message { call_id: id, ..Message::new(Role::Tool, "Not done.") });
        }
        (out, stable)
    }

    fn system(&self) -> String {
        let mut s = String::new();
        if !self.cfg.instructions.trim().is_empty() {
            s.push_str(self.cfg.instructions.trim());
            s.push_str("\n\n");
        }
        s.push_str(&self.protocol.how_to_reply(&self.form()));
        if !self.skills.is_empty() {
            s.push_str("Skills you can load with use_skill:\n");
            for k in &self.skills {
                s.push_str(&format!("  - {}: {}\n", k.name, k.description.chars().take(400).collect::<String>()));
            }
        }
        for g in &self.guidance {
            s.push_str(g);
            s.push('\n');
        }
        if self.searching() {
            let names: Vec<&str> = self.known().filter(|t| self.hidden(t)).map(|t| t.name.as_str()).collect();
            if !names.is_empty() {
                s.push_str(&format!("Other tools, by name only: {}. Find one with {FIND_TOOL} before calling it.\n", names.join(", ")));
            }
        }
        if self.cfg.require_plan && self.has_ext() && !self.protocol.native() {
            s.push_str(crate::plan::PLACES_HELP);
            s.push('\n');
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
        if from > 0 || self.old_count > 0 {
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
        if self.turns[from..].iter().any(|t| !matches!(t, Turn::Aside(_))) {
            s.push('\n');
            let mut first = true;
            for (ti, t) in self.turns.iter().enumerate().skip(from) {
                if matches!(t, Turn::Aside(_)) {
                    continue;
                }
                if !first {
                    s.push('\n');
                }
                first = false;
                match t {
                    Turn::Aside(_) => {}
                    Turn::Model(m, _) => s.push_str(&format!("You: {m}")),
                    Turn::Person(m) => s.push_str(&format!("Person: {m}")),
                    Turn::Result(r, pics) => {
                        s.push_str("Result: ");
                        // Only after the model said the request was too long: long results are cut.
                        let r = &*match self.talk.room_chars {
                            Some(room) => clipped(r, clip_at(r, room / 2, str::len)),
                            None => Cow::Borrowed(r.as_str()),
                        };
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
        self.snapshot_value(pictures, None).to_string()
    }

    /// The snapshot as JSON. An agent at work beside the lead is saved with the lead's extensions
    /// (`lent`), and without the shared things, which the lead's snapshot holds.
    fn snapshot_value(&self, pictures: bool, lent: Option<&[Box<dyn Extension>]>) -> Value {
        let data = |d: &str| if pictures { d.to_owned() } else { String::new() };
        let turns: Vec<Value> = self
            .turns
            .iter()
            .map(|t| match t {
                Turn::Model(m, None) => json!(["m", m]),
                Turn::Model(m, Some(n)) => json!(["m", m, n.to_json()]),
                // A picture as [place, name, type, data]; its data is empty once it is no longer shown.
                Turn::Result(r, pics) if pics.is_empty() => json!(["r", r]),
                // An extension's pictures (the screen, a page) are never saved (contract, section 7).
                Turn::Result(r, pics) => json!(["r", r, pics.iter().map(|p| json!([p.at, p.file.name, p.file.mime, if p.ext { String::new() } else { data(&p.file.data) }])).collect::<Vec<_>>()]),
                Turn::Person(p) => json!(["p", p]),
                Turn::Aside(a) => json!(["a", a]),
            })
            .collect();
        let (phase, call, outcome) = match &self.phase {
            Phase::Idle => ("idle", Value::Null, Value::Null),
            Phase::Model => ("model", Value::Null, Value::Null),
            Phase::Summarize(n) => ("summarize", json!(n), Value::Null),
            Phase::PlanApproval => ("plan", Value::Null, Value::Null),
            Phase::Tool(c) => ("tool", call_json(c), Value::Null),
            Phase::Check(c) => ("check", call_json(c), Value::Null),
            Phase::Question(q) => ("question", json!(q), Value::Null),
            Phase::Done(o) => ("done", Value::Null, json!({"stop": o.stop.label(), "failed": matches!(o.stop, Stop::Failed(_)), "summary": o.summary, "data": o.data, "unsettled": o.unsettled.as_ref().map(call_json)})),
            Phase::Inspect(st) => ("inspect", json!({"id": st.id}), Value::Null),
            Phase::Approve(a) => ("approve", json!({"id": a.id, "why": a.why, "offers": a.offers.iter().map(|o| o.name()).collect::<Vec<_>>(), "judged": gate::judged_json(&a.judged)}), Value::Null),
            Phase::HandOver(h) => ("hand_over", json!({"id": h.id, "judged": gate::judged_json(&h.judged)}), Value::Null),
            Phase::Waiting => ("waiting", Value::Null, Value::Null),
        };
        let mut v = json!({
            "v": 2, "revision": self.revision, "needs": if self.has_ext() { json!(["extensions"]) } else { json!([]) },
            "task": self.task, "context": self.context, "plan": self.plan,
            "approved": self.approved, "confirmed": self.confirmed, "calls": self.calls,
            "calls_before_plan": self.calls_before_plan, "small_used": self.small_used,
            "next_id": self.next_id, "bad": self.bad, "turns": turns, "summary": self.summary, "memory": self.memory, "new_notes": self.new_notes, "memory_on": self.memory_on, "since": self.since_summary, "loaded": self.loaded,
            "batch_reply": self.batch_reply,
            "questions_on": self.questions_on, "pending_raw": self.pending_raw,
            "attachments": self.attachments.iter().map(|x| json!([x.name, x.mime, x.data])).collect::<Vec<_>>(),
            "queue": self.queue.iter().map(|c| json!({"id": c.id, "name": c.name, "args": c.args})).collect::<Vec<_>>(),
            "batch_done": self.batch_done.iter().map(|(c, r, pics)| json!({"id": c.id, "name": c.name, "args": c.args, "result": r, "pictures": pics.iter().map(|x| json!([x.name, x.mime, if self.ext_of(&c.name).is_some() { String::new() } else { data(&x.data) }])).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "phase": phase, "call": call, "outcome": outcome,
        });
        self.save_talk(&mut v);
        if !self.found.is_empty() {
            v["found"] = json!(self.found);
        }
        if self.old_count > 0 {
            v["old_count"] = json!(self.old_count);
        }
        if !self.old.is_empty() {
            // Handed off but not yet taken: kept, so nothing is lost.
            v["old"] = json!(self.old);
        }
        let all_exts = lent.unwrap_or_else(|| self.all_exts());
        if !all_exts.is_empty() {
            if lent.is_none() {
                let mut exts = serde_json::Map::new();
                for e in all_exts {
                    let info = e.info();
                    exts.insert(info.name, json!({"version": info.version, "state": e.save()}));
                }
                for (name, saved) in &self.ext_saved {
                    exts.insert(name.clone(), saved.clone());
                }
                v["extensions"] = Value::Object(exts);
                v["data"] = json!({"marks": gate::marks_json(&self.marks), "addresses": self.seen.to_json()});
                v["handed"] = json!(self.handed.iter().map(|(e, t, p, c)| json!([e, t, p, c])).collect::<Vec<_>>());
                v["permissions"] = json!({
                    "task": self.grants.iter().filter(|g| !g.always).map(gate::grant_json).collect::<Vec<_>>(),
                    "kept": self.kept.iter().map(|(e, t, j)| json!([e, t, gate::judgement_json(j)])).collect::<Vec<_>>(),
                });
                if !self.plan_grants.is_empty() {
                    v["permissions"]["plan"] = json!(self.plan_grants.iter().map(gate::grant_json).collect::<Vec<_>>());
                }
            }
            v["open"] = match &self.open {
                Some(o) => json!({
                    "call": o.call, "ext": o.ext.and_then(|i| all_exts.get(i)).map(|e| e.info().name), "tool": o.tool, "args": o.args,
                    "judged": o.judged.as_ref().map(gate::judged_json), "approved": o.approved.as_ref().map(gate::judgement_json), "changes": o.changes,
                }),
                None => Value::Null,
            };
            v["rest"] = json!(self.rest.iter().map(|(n, a)| json!([n, a])).collect::<Vec<_>>());
            v["batch_stop"] = json!(self.batch_stop);
            v["unsettled"] = self.unsettled.as_ref().map(call_json).unwrap_or(Value::Null);
            v["agent"] = json!(self.id.0);
            v["next_agent"] = json!(self.next_agent);
            if let Some(c) = &self.child {
                // The specialist holds the shared things while it works: they are saved with it.
                v["child"] = serde_json::from_str(&c.snapshot_with(pictures)).unwrap_or(Value::Null);
                v["child_name"] = json!(self.child_name);
            }
        }
        self.save_team(&mut v, pictures);
        v
    }

    /// Rebuilds an agent from [`Agent::snapshot`] text. Give it the same tools (and a config).
    /// A task that had ended comes back ended.
    /// For a task with extensions, use [`Agent::open`].
    pub fn restore(cfg: Config, tools: Vec<Tool>, snapshot: &str) -> Result<Agent, String> {
        let v = parse_snapshot(snapshot)?;
        if v["needs"].as_array().is_some_and(|n| !n.is_empty()) {
            return Err("the snapshot was saved with extensions: open it with Agent::open".into());
        }
        Agent::fill(Agent::new(cfg, tools), &v)
    }

    /// Opens a saved task, with extensions or without. Refuses a snapshot older than
    /// `with.latest`, one that needs an extension the host did not give (unless it is in
    /// `with.without`), and one an extension cannot load. A call that had been handed to the host
    /// comes back as [`Step::Check`], never as a second [`Step::Run`]. Get the step with
    /// [`Agent::resume`].
    pub fn open(cfg: Config, tools: Vec<Tool>, snapshot: &str, with: Reopen) -> Result<Agent, AgentError> {
        let v = parse_snapshot(snapshot).map_err(AgentError::BadSnapshot)?;
        let revision = v["revision"].as_u64().unwrap_or(0);
        if with.latest.is_some_and(|l| revision < l) {
            return Err(AgentError::OldSnapshot);
        }
        let saved = v["extensions"].as_object().cloned().unwrap_or_default();
        let given: Vec<String> = with.extensions.iter().map(|e| e.info().name).collect();
        for name in saved.keys() {
            if !given.contains(name) && !with.without.contains(name) {
                return Err(AgentError::MissingExtension(name.clone()));
            }
        }
        let mut a = Agent::new(cfg, tools);
        if !with.specialists.is_empty() {
            a = a.with_specialists(with.specialists);
        }
        if !with.skills.is_empty() {
            a = a.with_skills(with.skills);
        }
        let mut a = a.with_extensions(with.extensions, with.rules, with.always)?;
        for e in &mut a.exts {
            let name = e.info().name;
            if let Some(s) = saved.get(&name) {
                e.load(s["version"].as_str().unwrap_or(""), &s["state"]).map_err(|why| AgentError::Extension { name: name.clone(), why })?;
            }
        }
        for name in &with.without {
            if let Some(s) = saved.get(name) {
                a.ext_saved.push((name.clone(), s.clone()));
                a.trace.push(Event { kind: "without", text: format!("opened without the extension {name}") });
            }
        }
        // The helper tool must be there before the calls that name it are read.
        let a = match with.team.clone() {
            Some(t) => a.with_team(t),
            None => a,
        };
        let mut a = Agent::fill(a, &v).map_err(AgentError::BadSnapshot)?;
        if v["child"].is_object() {
            let Phase::Tool(call) = a.phase.clone() else {
                return Err(AgentError::BadSnapshot("a specialist is saved, but not the call that started it".into()));
            };
            let mut child = a.make_child(&call).map_err(AgentError::BadSnapshot)?;
            child.id = AgentId(v["child"]["agent"].as_u64().unwrap_or(1) as u32);
            a.lend(&mut child);
            let mut child = Agent::fill(child, &v["child"]).map_err(AgentError::BadSnapshot)?;
            child.next_id = child.next_id.max(a.next_id);
            a.child_name = v["child_name"].as_str().unwrap_or("").to_owned();
            if !with.sealed {
                child.unseal();
            }
            a.child = Some(Box::new(child));
        }
        a.open_team(&v, with.team, with.sealed)?;
        if a.has_ext() && v["v"] == 1 {
            // Saved before marks existed: nobody knows what was read.
            a.marks.add(&Marks::both());
        }
        if !with.sealed {
            a.unseal();
        }
        Ok(a)
    }

    /// Nothing in the snapshot can be trusted to give more than it takes: permissions, kept yeses,
    /// known addresses and the plan's approval go, everything counts as read from outside and
    /// private, and an open call is judged again.
    fn unseal(&mut self) {
        self.grants.retain(|g| g.always);
        self.kept.clear();
        self.plan_grants.clear();
        self.seen = Seen::default();
        self.approved = !self.cfg.require_plan;
        if self.has_ext() {
            self.marks.add(&Marks::both());
        }
        if let Some(o) = self.open.as_mut() {
            o.approved = None;
        }
        if matches!(self.phase, Phase::Inspect(_) | Phase::Approve(_) | Phase::HandOver(_)) && self.open.as_ref().is_some_and(|o| o.ext.is_some()) {
            let _ = self.look_or_judge();
        }
    }

    /// Everything in a snapshot of either version, put back into an agent that has its tools.
    fn fill(mut a: Agent, v: &Value) -> Result<Agent, String> {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        a.revision = v["revision"].as_u64().unwrap_or(0);
        a.next_agent = v["next_agent"].as_u64().unwrap_or(1) as u32;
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
            Ok(ToolCall { id: c["id"].as_u64().unwrap_or(0) as u32, name: name.to_owned(), args: c["args"].clone(), risk, ask: a.cfg.policy.asks(risk), summary: a.summary_for(name, &c["args"]), call: c["id"].as_u64().unwrap_or(0) as u32, agent: AgentId(0), judged: None })
        };
        // With extensions a batch waits in `rest`, to be judged: a queue would skip the gate.
        let judged_later = a.has_ext();
        for c in v["queue"].as_array().into_iter().flatten().filter(|_| !judged_later) {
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
                Some("m") => Turn::Model(body, Native::from_json(&t[2]).map(Box::new)),
                Some("p") => Turn::Person(body),
                Some("a") => Turn::Aside(body),
                _ => Turn::Result(
                    body,
                    t[2].as_array().into_iter().flatten().map(|p| Kept { at: p[0].as_u64().unwrap_or(0) as usize, file: file_of(&p[1], &p[2], &p[3]), ext: false }).collect(),
                ),
            });
        }
        a.load_talk(&v["talk"]);
        a.old_count = v["old_count"].as_u64().unwrap_or(0) as usize;
        a.old = v["old"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect();
        a.found = v["found"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect();
        // An agent saved beside the lead has none of the shared things: they stay as lent.
        let shared = !(v["team_member"] == true);
        if a.has_ext() && shared {
            a.marks = gate::marks_from(&v["data"]["marks"]);
            a.seen = Seen::from_json(&v["data"]["addresses"]);
            a.handed = v["handed"].as_array().into_iter().flatten().map(|h| (h[0].as_str().unwrap_or("").to_owned(), h[1].as_str().unwrap_or("").to_owned(), h[2].as_str().unwrap_or("").to_owned(), h[3].as_u64().unwrap_or(0) as u32)).collect();
            a.grants.extend(v["permissions"]["task"].as_array().into_iter().flatten().map(|g| {
                let mut g = gate::grant_from(g);
                g.always = false;
                g
            }));
            a.plan_grants = v["permissions"]["plan"].as_array().into_iter().flatten().map(|g| {
                let mut g = gate::grant_from(g);
                g.always = false;
                g
            }).collect();
            a.kept = v["permissions"]["kept"].as_array().into_iter().flatten().map(|k| (k[0].as_str().unwrap_or("").to_owned(), k[1].as_str().unwrap_or("").to_owned(), gate::judgement_from(&k[2]))).collect();
        }
        if a.has_ext() {
            a.rest = v["rest"].as_array().into_iter().flatten().map(|c| (c[0].as_str().unwrap_or("").to_owned(), c[1].clone())).collect();
            a.batch_stop = v["batch_stop"].as_bool().unwrap_or(false);
            if v["unsettled"].is_object() {
                a.unsettled = Some(a.call_from(&v["unsettled"]));
            }
            let o = &v["open"];
            if o.is_object() {
                let ext = o["ext"].as_str().and_then(|n| a.exts.iter().position(|e| e.info().name == n));
                if o["ext"].is_string() && ext.is_none() {
                    // Its extension was left out: the call cannot go on.
                    let started = v["phase"] == "tool";
                    let why = if started { "It is not known whether this happened; its tool is not available now. Look before doing it again." } else { "Not done: its tool is not available now." };
                    a.turns.push(Turn::Model(json!({"tool": o["tool"], "args": o["args"]}).to_string(), None));
                    a.turns.push(told(why.into()));
                    a.phase = Phase::Model;
                    return Ok(a);
                }
                if ext.is_none() && o["tool"] != REMEMBER {
                    return Err("the snapshot's open call has no extension".into());
                }
                if ext.is_none() && v["phase"] != "approve" {
                    return Err("the snapshot's note is in a step that cannot hold it".into());
                }
                a.open = Some(Open {
                    call: o["call"].as_u64().unwrap_or(0) as u32,
                    ext,
                    tool: o["tool"].as_str().unwrap_or("").to_owned(),
                    args: o["args"].clone(),
                    judged: o["judged"].is_object().then(|| gate::judged_from(&o["judged"])),
                    approved: o["approved"].is_object().then(|| gate::judgement_from(&o["approved"])),
                    changes: o["changes"].as_u64().unwrap_or(0) as u32,
                    restored: true,
                });
            }
        }
        let open_part = |a: &Agent| a.open.as_ref().map(|o| (o.call, o.tool.clone(), o.args.clone(), o.judged.clone()));
        a.phase = match v["phase"].as_str().unwrap_or("") {
            "inspect" | "approve" | "hand_over" if a.open.is_none() => return Err("the snapshot is waiting on a call it does not describe".into()),
            "inspect" => {
                let (call, tool, args, _) = open_part(&a).expect("checked");
                Phase::Inspect(Inspect { id: v["call"]["id"].as_u64().unwrap_or(0) as u32, call, agent: a.id, tool, args })
            }
            "approve" => {
                let (call, ..) = open_part(&a).expect("checked");
                let offers = v["call"]["offers"].as_array().into_iter().flatten().filter_map(|o| Answer::from_name(o.as_str().unwrap_or(""))).collect();
                Phase::Approve(Approval { id: v["call"]["id"].as_u64().unwrap_or(0) as u32, call, agent: a.id, judged: gate::judged_from(&v["call"]["judged"]), why: v["call"]["why"].as_str().unwrap_or("").to_owned(), offers })
            }
            "hand_over" => {
                let (call, ..) = open_part(&a).expect("checked");
                Phase::HandOver(HandOver { id: v["call"]["id"].as_u64().unwrap_or(0) as u32, call, agent: a.id, judged: gate::judged_from(&v["call"]["judged"]) })
            }
            // An extension's call that was handed over may have happened: it is checked, not run again.
            "tool" | "check" if a.ext_of(v["call"]["name"].as_str().unwrap_or("")).is_some() => Phase::Check(a.call_from(&v["call"])),
            "check" => Phase::Check(a.call_from(&v["call"])),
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
                // What a guard or the data rule raised stays raised.
                let judged = v["call"]["judged"].is_object().then(|| gate::judged_from(&v["call"]["judged"]));
                Phase::Tool(ToolCall {
                    id: v["call"]["id"].as_u64().unwrap_or(0) as u32,
                    name: name.to_owned(),
                    args: v["call"]["args"].clone(),
                    risk,
                    ask: a.cfg.policy.asks(risk) || v["call"]["ask"].as_bool().unwrap_or(false) || judged.is_some(),
                    summary: a.summary_for(name, &v["call"]["args"]),
                    call: v["call"]["id"].as_u64().unwrap_or(0) as u32,
                    agent: a.id,
                    judged,
                })
            }
            "question" => Phase::Question(v["call"].as_str().unwrap_or("").to_owned()),
            "waiting" => Phase::Waiting,
            "done" => {
                let label = v["outcome"]["stop"].as_str().unwrap_or("done").to_owned();
                let stop = if v["outcome"]["failed"].as_bool().unwrap_or(false) {
                    Stop::Failed(label.trim_start_matches("stopped: ").to_owned())
                } else {
                    match label.as_str() {
                        "stopped at the call limit" => Stop::CallLimit,
                        l if l.starts_with("stopped at the ") && l.ends_with(" limit") => Stop::Limit(l["stopped at the ".len()..l.len() - " limit".len()].to_owned()),
                        "plan not approved" => Stop::Declined,
                        "stopped" => Stop::Stopped,
                        _ => Stop::Done,
                    }
                };
                let unsettled = v["outcome"]["unsettled"].is_object().then(|| a.call_from(&v["outcome"]["unsettled"]));
                Phase::Done(Outcome { stop, summary: v["outcome"]["summary"].as_str().unwrap_or("").to_owned(), calls: a.calls, data: v["outcome"]["data"].clone(), unsettled })
            }
            _ => Phase::Idle,
        };
        Ok(a)
    }
}

/// A call as a snapshot keeps it.
fn call_json(c: &ToolCall) -> Value {
    json!({"id": c.id, "name": c.name, "args": c.args, "call": c.call, "ask": c.ask, "judged": c.judged.as_ref().map(gate::judged_json)})
}

/// The snapshot's JSON, if this version can read it: version 1, or 2 with what it needs.
fn parse_snapshot(snapshot: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(snapshot).map_err(|_| "the snapshot is not JSON".to_string())?;
    if v["v"] != 1 && v["v"] != 2 {
        return Err("the snapshot is from another version".into());
    }
    if v["v"] == 2 {
        if !v["revision"].is_u64() || !v["turns"].is_array() || !v["needs"].is_array() {
            return Err("the snapshot is missing a needed field".into());
        }
        if let Some(n) = v["needs"].as_array().into_iter().flatten().find(|n| !matches!(n.as_str(), Some("extensions" | "team"))) {
            return Err(format!("the snapshot needs {n}, which this version does not understand"));
        }
    }
    Ok(v)
}

impl Agent {
    /// A call from a snapshot, even when its tool is gone (it is then only told about).
    fn call_from(&self, c: &Value) -> ToolCall {
        let name = c["name"].as_str().unwrap_or("");
        let risk = self.tools.iter().find(|t| t.name == name).map(|t| t.risk).unwrap_or(Risk::Read);
        let id = c["id"].as_u64().unwrap_or(0) as u32;
        ToolCall {
            id,
            name: name.to_owned(),
            args: c["args"].clone(),
            risk,
            ask: false,
            summary: self.summary_for(name, &c["args"]),
            call: c["call"].as_u64().unwrap_or(id as u64) as u32,
            agent: self.id,
            judged: c["judged"].is_object().then(|| gate::judged_from(&c["judged"])),
        }
    }
}

/// The first JSON object in the text that looks like an answer (it has `plan`, `tool` or
/// `final`), even when the model wrote words around it or a second object after it. Falls back
/// to the first object that parses at all.
pub(crate) fn first_action_object(text: &str) -> Result<Value, String> {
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
pub(crate) fn strip_thinking(text: &str) -> String {
    let mut out = text.to_owned();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out
}
