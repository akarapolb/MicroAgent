//! # MicroAgent
//!
//! A tiny agent loop to embed in any app. You bring the model and the tools; MicroAgent
//! brings the plan, the approvals, the limits and a snapshot you can resume from.
//!
//! It does **no I/O**. It never calls a model and never runs a tool: it tells you what to
//! do next and you tell it what happened. So it fits any architecture: blocking, async,
//! a GUI that waits for a click, a server, WebAssembly.
//!
//! ## The whole contract
//!
//! Implement [`Host`] (three functions) and call [`run`]:
//!
//! ```
//! use microagent::{run, Agent, Config, Host, Kind, ModelRequest, Risk, Tool, ToolCall, ToolOutput};
//!
//! struct MyApp;
//! impl Host for MyApp {
//!     // 1. Call your model. Any model: it only has to return text.
//!     fn ask_model(&mut self, _req: &ModelRequest) -> Result<String, String> {
//!         Ok(r#"{"final":"hello"}"#.into()) // a real app sends req.system and req.prompt
//!     }
//!     // 2. Run a tool the model asked for.
//!     fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
//!         ToolOutput::ok(format!("ran {}", call.name))
//!     }
//!     // 3. (optional) approve_plan and approve_call let a person say yes or no.
//! }
//!
//! let tools = vec![Tool::new("lookup", "Look something up").arg("q", Kind::Text, "What to find").risk(Risk::Read)];
//! let mut agent = Agent::new(Config { require_plan: false, ..Config::default() }, tools);
//! let outcome = run(&mut agent, &mut MyApp, "Say hello", "");
//! assert_eq!(outcome.summary, "hello");
//! ```
//!
//! ## Driving it yourself
//!
//! [`Agent`] is a state machine. `start`, `reply`, `approve_plan` and `result` each return
//! the next [`Step`]: ask the model, show a plan, run a tool, or done. [`Agent::snapshot`]
//! and [`Agent::restore`] let a task survive a restart. With [`Config::chat`] the agent keeps
//! the conversation, and [`Agent::say`] carries on after it has finished.
//!
//! MicroAgent is MIT licensed and has one dependency, `serde_json`.

mod agent;
mod builtin;
mod extension;
mod gate;
mod history;
mod improve;
mod host;
mod marks;
pub mod mcp;
mod model;
mod plan;
mod plugin;
mod protocol;
mod providers;
mod recipe;
mod reply_check;
mod sandbox;
mod schedule;
mod skill;
mod stream;
mod tool;
mod tool_search;
mod toolbox;
mod types;
mod veil;
mod wire;

pub use agent::{Agent, Attachment, Config, Price, Event, ModelRequest, Outcome, Part, Placed, Ready, Step, Stop, Team, ASK_USER, DELEGATE, HELPER, REMEMBER, USE_SKILL};
pub use improve::{Improvement, Improvements, Note, Notebook, Source, IMPROVEMENT_PREFIX, MAX_IMPROVEMENT_CHARS};
pub use history::{estimate_tokens, newest_that_fit, too_long, Chunks, History, Window};
pub use host::{run, say, Host};
pub use reply_check::{CheckedStream, ReplyCheck};
pub use recipe::{Param, Recipe, Specialist};
pub use sandbox::{Limits, Run, Sandbox};
pub use schedule::Trigger;
pub use skill::{Skill, MAX_SKILL_CHARS};
pub use stream::FinalStream;
pub use extension::{Context, Extension, Info, Proposed};
pub use gate::{Answer, Effect, Ended, Fact, Grant, Judged, Judgement, Level, Marks, Origin, Private, Rules, Sends, Verdict};
pub use marks::{normalize_address, site_of};
pub use model::{Block, Call, Job, Message, Reply, Role, Span, Usage};
pub use plan::{PlanPlace, MAX_PLAN_PLACES};
pub use plugin::{Ceiling, Manifest, ManifestError, Plugin, PluginArg, PluginError, PluginTool, Publishers, Review, Trust, Trusted, MAX_PLUGIN_NAME, PLUGIN_PREFIX, PLUGIN_SKILL};
pub use protocol::{Form, Move, NativeProtocol, Protocol, TextProtocol, PROPOSE_PLAN};
pub use tool_search::{FIND_TOOL, MAX_FOUND};
pub use toolbox::Toolbox;
pub use tool::{Arg, Kind, Policy, Risk, Tool, ToolCall, ToolOutput};
pub use types::{AgentError, AgentId, Approval, HandOver, Input, Inspect, Reopen};
pub use veil::Veil;
pub use wire::{error_json, WIRE};
