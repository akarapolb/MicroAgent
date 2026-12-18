//! The new steps an agent with extensions can return, and the errors of the methods that answer them.

use std::fmt;

use serde_json::Value;

use crate::agent::Attachment;
use crate::extension::Extension;
use crate::gate::{Answer, Grant, Judged, Marks, Rules};
use crate::recipe::Specialist;
use crate::skill::Skill;

/// Which agent a step belongs to: 0 is the lead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentId(pub u32);

/// Look at something now, and give the facts with [`crate::Agent::facts`]: the element a click is
/// for, as the page shows it now.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Inspect {
    /// The number of this step.
    pub id: u32,
    /// The same for every step about one call.
    pub call: u32,
    pub agent: AgentId,
    pub tool: String,
    pub args: Value,
}

/// Show this to the person, then give their answer with [`crate::Agent::decide`]. The real call
/// comes only after a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Approval {
    /// The number of this one question, so an old yes cannot answer a new one.
    pub id: u32,
    pub call: u32,
    pub agent: AgentId,
    /// Everything to show: the title, the place, the facts and the text that would be sent.
    pub judged: Judged,
    /// Why it asks, in one sentence.
    pub why: String,
    /// The answers that are allowed here. Any other is an error.
    pub offers: Vec<Answer>,
}

/// Only the person may do this, such as typing a card number. Let them, then say what became of it
/// with [`crate::Agent::handed`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HandOver {
    pub id: u32,
    pub call: u32,
    pub agent: AgentId,
    pub judged: Judged,
}

/// Why an answer was not taken. Nothing changed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AgentError {
    /// It is not what the agent is waiting for.
    WrongStep,
    /// The number of another step.
    WrongCall,
    /// An answer the step did not offer, such as "always" for a purchase.
    NotOffered(Answer),
    DuplicateTool(String),
    /// Two extensions with one name, or a name the kernel keeps for itself.
    DuplicateExtension(String),
    MissingExtension(String),
    /// An older saved task than the host has seen.
    OldSnapshot,
    BadSnapshot(String),
    Extension { name: String, why: String },
    /// An answer in JSON that this version cannot read.
    BadAnswer(String),
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AgentError::WrongStep => write!(f, "that is not what the agent is waiting for"),
            AgentError::WrongCall => write!(f, "that is the number of another step"),
            AgentError::NotOffered(a) => write!(f, "the answer {} was not offered", a.name()),
            AgentError::DuplicateTool(n) => write!(f, "two tools are called {n}"),
            AgentError::DuplicateExtension(n) => write!(f, "the extension name {n} is taken"),
            AgentError::MissingExtension(n) => write!(f, "the extension {n} is missing"),
            AgentError::OldSnapshot => write!(f, "the saved task is older than one already seen"),
            AgentError::BadSnapshot(why) => write!(f, "the saved task cannot be opened: {why}"),
            AgentError::Extension { name, why } => write!(f, "the extension {name}: {why}"),
            AgentError::BadAnswer(why) => write!(f, "the answer cannot be read: {why}"),
        }
    }
}

impl std::error::Error for AgentError {}

/// The start of a task, with what each part of it contains. See [`crate::Agent::begin`].
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Input {
    /// The person's words.
    pub task: String,
    pub context: String,
    /// What the context contains; `None` counts as both outside and private.
    pub context_marks: Option<Marks>,
    /// Files, each with what it contains; `None` counts as both outside and private.
    pub attachments: Vec<(Attachment, Option<Marks>)>,
}

impl Input {
    pub fn new(task: &str) -> Input {
        Input { task: task.to_owned(), ..Input::default() }
    }

    pub fn context(mut self, text: &str, marks: Marks) -> Input {
        self.context = text.to_owned();
        self.context_marks = Some(marks);
        self
    }

    pub fn attach(mut self, file: Attachment, marks: Marks) -> Input {
        self.attachments.push((file, Some(marks)));
        self
    }
}

/// What [`crate::Agent::open`] needs besides the snapshot: everything that is the host's, not the
/// task's.
#[non_exhaustive]
pub struct Reopen {
    pub extensions: Vec<Box<dyn Extension>>,
    pub rules: Rules,
    /// The permissions the person gave with "always", as the host stored them.
    pub always: Vec<Grant>,
    pub specialists: Vec<Specialist>,
    pub skills: Vec<Skill>,
    /// Extensions the host leaves out on purpose. Their saved state is kept and written back.
    pub without: Vec<String>,
    /// The host checked its seal on the snapshot, and it is intact. Without it, permissions, kept
    /// yeses, known addresses and the plan's approval are dropped, and everything counts as
    /// outside and private.
    pub sealed: bool,
    /// The newest revision the host knows of. An older snapshot is refused.
    pub latest: Option<u64>,
    /// How agents may work side by side, as given to [`crate::Agent::with_team`]. Needed to open a
    /// task saved with agents at work beside the lead.
    pub team: Option<crate::agent::Team>,
}

impl Reopen {
    pub fn new(extensions: Vec<Box<dyn Extension>>) -> Reopen {
        Reopen { extensions, rules: Rules::default(), always: Vec::new(), specialists: Vec::new(), skills: Vec::new(), without: Vec::new(), sealed: false, latest: None, team: None }
    }

    pub fn rules(mut self, rules: Rules) -> Reopen {
        self.rules = rules;
        self
    }

    pub fn always(mut self, always: Vec<Grant>) -> Reopen {
        self.always = always;
        self
    }

    pub fn specialists(mut self, specialists: Vec<Specialist>) -> Reopen {
        self.specialists = specialists;
        self
    }

    pub fn skills(mut self, skills: Vec<Skill>) -> Reopen {
        self.skills = skills;
        self
    }

    pub fn without(mut self, names: &[&str]) -> Reopen {
        self.without = names.iter().map(|n| (*n).to_owned()).collect();
        self
    }

    pub fn sealed(mut self, sealed: bool) -> Reopen {
        self.sealed = sealed;
        self
    }

    pub fn latest(mut self, revision: u64) -> Reopen {
        self.latest = Some(revision);
        self
    }

    pub fn team(mut self, team: crate::agent::Team) -> Reopen {
        self.team = Some(team);
        self
    }
}
