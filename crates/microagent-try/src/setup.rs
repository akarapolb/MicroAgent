//! A scenario as data: the task, the scripted model, the tools and extensions, the fake world, and
//! how to say what happened. The command line drives it with the native loop (`drive.rs`) and
//! the web page with the JSON runner (`wire.rs`), so there is one set of scenarios.

use microagent::{Agent, AgentError, Config, Extension, Reopen, Rules, Tool};

use crate::drive::{Played, World};

/// A plugin the person must agree to before the task starts: what to show them.
#[derive(Clone, Debug, Default)]
pub struct Install {
    /// What the plugin is and what it may do, one line each.
    pub lines: Vec<String>,
    /// What to read with care before agreeing.
    pub warnings: Vec<String>,
}

pub struct Setup {
    pub task: &'static str,
    /// What the scripted model says, one reply per turn.
    pub script: &'static [&'static str],
    /// The host's own tools.
    pub tools: fn() -> Vec<Tool>,
    /// The extensions, made fresh for a new agent and again when a snapshot is opened.
    pub extensions: Box<dyn Fn() -> Vec<Box<dyn Extension>>>,
    /// What the host's driver acts on.
    pub world: Box<dyn World>,
    /// Asked before the task: installing a plugin. No means the task never starts.
    pub install: Option<Install>,
    /// When the host is handed a call to this tool: save, carry it out, "lose power" before
    /// reporting it, and open the snapshot again.
    pub restart_at: Option<&'static str>,
    /// The last line: what happened in the world.
    pub result: fn(&dyn World, &Played, &Agent) -> String,
}

impl Setup {
    /// A new agent for the task.
    pub fn agent(&self, config: Config) -> Agent {
        Agent::new(config, (self.tools)()).with_extensions((self.extensions)(), Rules::default(), vec![]).expect("the names are free")
    }

    /// The agent again, from a snapshot. `sealed`: the host checked the saved text is its own and
    /// unchanged (here it never left memory); an unsealed one loses its permissions.
    pub fn reopen(&self, config: Config, snapshot: &str) -> Result<Agent, AgentError> {
        Agent::open(config, (self.tools)(), snapshot, Reopen::new((self.extensions)()).sealed(true))
    }
}

/// The world as its own type, for a scenario's result line.
pub fn world_as<T: 'static>(world: &dyn World) -> &T {
    world.as_any().downcast_ref::<T>().expect("the scenario's own world")
}
