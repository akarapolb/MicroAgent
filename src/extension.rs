//! The contract for an extension: a set of tools that knows what each call would do.
//!
//! Stable: the browser, files, computer, terminal, mail and plugins all work on it as it is. Every
//! method has a careful default, and a later version only adds a method with a careful default, so
//! an extension written today keeps compiling and keeps its meaning. What the types it uses may
//! gain is listed in `docs/promises.md`.

use serde_json::Value;

use crate::gate::{Judged, Judgement, Marks, Origin, Verdict};
use crate::marks::Seen;
use crate::tool::{Tool, ToolCall, ToolOutput};
use crate::types::AgentId;

/// A set of tools with its own rules, such as the browser. The kernel asks it what each of its
/// calls would do, and decides from that; the extension never decides by itself that something is
/// fine. Guards are extensions with no tools.
pub trait Extension: Send + Sync {
    /// Its name, unique among the extensions of a task, and its version.
    fn info(&self) -> Info;

    fn tools(&self) -> Vec<Tool> {
        Vec::new()
    }

    /// Fixed text for the model, read once when the extension is installed.
    fn guidance(&self) -> String {
        String::new()
    }

    /// Whether the host must look at the thing now (a [`crate::Step::Inspect`]) before this call
    /// can be judged, as for a click on a page that may have changed.
    fn needs_facts(&self, _call: &Proposed, _ctx: &Context) -> bool {
        false
    }

    /// What one of its own calls would do, from the facts the host gave (`Null` when it needed none).
    fn judge(&self, _call: &Proposed, _facts: &Value, _ctx: &Context) -> Judgement {
        Judgement::unclear()
    }

    /// Sees the result of one of its own calls first, and may change it.
    fn absorb(&mut self, _call: &ToolCall, out: ToolOutput) -> ToolOutput {
        out
    }

    /// Every call, the host's own tools included. It can only make the verdict stricter, or refuse
    /// with a reason.
    fn guard(&self, _call: &Judged, _args: &Value, _ctx: &Context) -> Verdict {
        Verdict::free()
    }

    /// Every text that enters the task, with its marks, so a guard can compare later.
    fn saw(&mut self, _text: &str, _marks: &Marks) {}

    /// Its own state, for the snapshot.
    fn save(&self) -> Value {
        Value::Null
    }

    /// Its state back, as saved by the version named.
    fn load(&mut self, _saved_by: &str, _state: &Value) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Info {
    pub name: String,
    pub version: String,
}

impl Info {
    pub fn new(name: &str, version: &str) -> Info {
        Info { name: name.to_owned(), version: version.to_owned() }
    }
}

/// A call the model asked for, before anything was decided about it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Proposed {
    pub agent: AgentId,
    pub tool: String,
    pub args: Value,
}

/// What an extension may know about the task. Read only.
pub struct Context<'a> {
    pub(crate) agent: AgentId,
    pub(crate) marks: &'a Marks,
    pub(crate) seen: &'a Seen,
    /// Each call handed over so far: its extension, tool, place and number.
    pub(crate) handed: &'a [(String, String, String, u32)],
}

impl Context<'_> {
    /// The agent the call belongs to.
    pub fn agent(&self) -> AgentId {
        self.agent
    }

    /// What has been read so far.
    pub fn marks(&self) -> &Marks {
        self.marks
    }

    /// Where an address came from, for opening it on `place`, the site it leads to.
    pub fn origin(&self, address: &str, place: &str) -> Origin {
        self.seen.origin(address, place)
    }

    /// The places this extension's calls were handed over for so far: to the host to carry out,
    /// or to the person.
    pub fn places(&self, extension: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (e, _, p, _) in self.handed {
            if e == extension && !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }

    /// How many calls to this tool were handed over so far, to the host or the person. Each call
    /// counts once, however many steps it took.
    pub fn count(&self, extension: &str, tool: &str) -> u32 {
        self.handed.iter().filter(|(e, t, _, _)| e == extension && t == tool).count() as u32
    }
}
