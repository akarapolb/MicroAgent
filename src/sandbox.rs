//! A sandbox for a plugin's code: an interface the host implements. The host runs the code (in
//! WebAssembly, a container, another process); the library only says what may run, with what,
//! and within which limits, and reads what came back as outside and private text. A sandbox adds
//! a dependency to the host, never to MicroAgent.
//!
//! ```
//! use microagent::{Ceiling, Effect, Limits, Manifest, Plugin, Run, Sandbox};
//! struct Echo;
//! impl Sandbox for Echo {
//!     fn run(&mut self, run: &Run<'_>) -> Result<String, String> {
//!         Ok(format!("{} got {}", run.tool.name, run.args))
//!     }
//! }
//! let m = Manifest::parse(r#"{"name":"echo","version":"1","description":"d","tools":[{"name":"say","description":"Say it","effects":["look"]}]}"#).unwrap();
//! let plugin = Plugin::new(m.clone(), &m, Ceiling::lowest()).unwrap();
//! # let _ = (plugin, Echo, Limits::default());
//! ```

use serde_json::Value;

use crate::gate::Marks;
use crate::plugin::{Manifest, Plugin, PluginTool};
use crate::tool::{ToolCall, ToolOutput};

/// What one call may use. The host sets them; a plugin cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The longest it may run, in milliseconds.
    pub ms: u64,
    /// The most memory it may use, in bytes.
    pub memory: u64,
    /// The most characters of its answer the model reads; the rest is cut.
    pub output: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { ms: 5_000, memory: 64 * 1024 * 1024, output: 20_000 }
    }
}

impl Limits {
    pub fn new(ms: u64, memory: u64, output: usize) -> Limits {
        Limits { ms, memory, output }
    }
}

/// One call for the sandbox to run.
#[non_exhaustive]
pub struct Run<'a> {
    /// The manifest the person agreed to. Its `needs` are all the sandbox may grant: no network,
    /// files or anything else it does not name.
    pub plugin: &'a Manifest,
    /// The tool, as the person agreed to it. `remote` names its code where that differs.
    pub tool: &'a PluginTool,
    /// The arguments, already checked against the tool's.
    pub args: &'a Value,
    pub limits: &'a Limits,
}

/// What the host implements to run a plugin's code. It runs one call and gives back its text, or
/// why it could not: out of time or memory, asking for something it was not granted, a crash.
pub trait Sandbox {
    fn run(&mut self, run: &Run<'_>) -> Result<String, String>;
}

impl Plugin {
    /// Runs a call in the host's sandbox, if the kernel judged it as one of this plugin's tools;
    /// otherwise nothing runs. The answer is cut to `limits.output` and marked as outside and
    /// private; a failure becomes an error for the model.
    pub fn run_in(&self, sandbox: &mut dyn Sandbox, call: &ToolCall, limits: &Limits) -> ToolOutput {
        let judged = call.judged.as_ref().is_some_and(|j| j.extension == self.name());
        let tool = match self.tool(&call.name) {
            Some(t) if judged => t,
            _ => return ToolOutput::error(format!("{} is not a call the plugin {} may run here", call.name, self.manifest().name)).marked(Marks::both()),
        };
        let run = Run { plugin: self.manifest(), tool, args: &call.args, limits };
        let out = match sandbox.run(&run) {
            Ok(text) => ToolOutput::ok(cut(text, limits.output)),
            Err(why) => ToolOutput::error(cut(why, limits.output)),
        };
        out.marked(Marks::both())
    }
}

fn cut(mut text: String, most: usize) -> String {
    if let Some((i, _)) = text.char_indices().nth(most) {
        let rest = text[i..].chars().count();
        text.truncate(i);
        text.push_str(&format!("\n[{rest} more characters cut]"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn long_answers_are_cut() {
        assert_eq!(cut("abcdef".into(), 4), "abcd\n[2 more characters cut]");
        assert_eq!(cut("abc".into(), 4), "abc");
        assert_eq!(cut("กขคง".into(), 2), "กข\n[2 more characters cut]");
    }
}
