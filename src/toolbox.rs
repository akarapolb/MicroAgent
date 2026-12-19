//! The Toolbox (build part 10.7): each of the host's own tools kept with the code that runs it.
//!
//! Without it, a tool is described in one place (the list given to [`crate::Agent::new`]) and run in
//! another (the host's `run_tool`), joined only by its name, so a tool with no code shows up only
//! when the model calls it. A `Toolbox` keeps the two together, and
//! [`crate::Agent::tools_without_code`] finds any tool with no code before the task starts.
//!
//! It is optional: a plain list of tools with the host's own `run_tool` works as before. It does not
//! skip the gate: run only the calls the agent hands over ([`crate::Step::Run`]), and when a call
//! has `ask` set, only after the person said yes. A host in another language, which cannot put its
//! functions here, passes the names it can run to `tools_without_code` instead.
//!
//! ```
//! use microagent::{Agent, Config, Kind, Tool, ToolCall, ToolOutput, Toolbox};
//!
//! struct App { invoices: Vec<String> }
//! let mut tools: Toolbox<App> = Toolbox::new();
//! tools
//!     .add(Tool::new("find_invoice", "Find an invoice by number").arg("number", Kind::Text, "The number"), |app: &mut App, call: &ToolCall| {
//!         let n = call.args["number"].as_str().unwrap_or("");
//!         match app.invoices.iter().find(|i| i.starts_with(n)) {
//!             Some(i) => ToolOutput::ok(i.clone()),
//!             None => ToolOutput::error(format!("no invoice {n}")),
//!         }
//!     })
//!     .expect("the name is free");
//! let agent = Agent::new(Config::default(), tools.list());
//! assert!(agent.tools_without_code(&tools.names()).is_empty());
//! let mut app = App { invoices: vec!["42: 1,000 THB".into()] };
//! let out = tools.run(&mut app, &ToolCall::new("find_invoice", serde_json::json!({"number": "42"})));
//! assert_eq!(out.text, "42: 1,000 THB");
//! ```

use std::fmt;

use crate::tool::{Tool, ToolCall, ToolOutput};
use crate::types::AgentError;

type Code<A> = Box<dyn Fn(&mut A, &ToolCall) -> ToolOutput + Send + Sync>;

/// The host's own tools, each with its code. `A` is whatever the code works on: the app.
pub struct Toolbox<A> {
    tools: Vec<Tool>,
    code: Vec<Code<A>>,
}

impl<A> Default for Toolbox<A> {
    fn default() -> Self {
        Toolbox { tools: Vec::new(), code: Vec::new() }
    }
}

impl<A> fmt::Debug for Toolbox<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Toolbox").field("tools", &self.names()).finish()
    }
}

impl<A> Toolbox<A> {
    pub fn new() -> Toolbox<A> {
        Toolbox::default()
    }

    /// Adds a tool with its code. An error if the name is taken, here or by the agent itself
    /// (`delegate`, `remember` and the like).
    pub fn add(&mut self, tool: Tool, code: impl Fn(&mut A, &ToolCall) -> ToolOutput + Send + Sync + 'static) -> Result<&mut Toolbox<A>, AgentError> {
        if crate::agent::reserved(&tool.name) || self.tools.iter().any(|t| t.name == tool.name) {
            return Err(AgentError::DuplicateTool(tool.name));
        }
        self.tools.push(tool);
        self.code.push(Box::new(code));
        Ok(self)
    }

    /// The descriptions, for [`crate::Agent::new`].
    pub fn list(&self) -> Vec<Tool> {
        self.tools.clone()
    }

    /// The names of the tools that have code here.
    pub fn names(&self) -> Vec<&str> {
        self.tools.iter().map(|t| t.name.as_str()).collect()
    }

    /// Runs the code for a call the agent handed over. A call to a tool with no code here gives a
    /// failed result, never a guess.
    pub fn run(&self, app: &mut A, call: &ToolCall) -> ToolOutput {
        match self.tools.iter().position(|t| t.name == call.name) {
            Some(i) => (self.code[i])(app, call),
            None => ToolOutput::error(format!("the app has no code for the tool {}", call.name)),
        }
    }
}
