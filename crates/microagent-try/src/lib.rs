//! # Try MicroAgent
//!
//! A playground: eight short scenarios, each in its own file under `src/scenarios/`, that show
//! what MicroAgent 1.0 does at each step. Offline by default: the model is a script and the shop,
//! folder, terminal and MCP server are fakes, so a run needs no key, costs nothing and is the same
//! every time.
//!
//! ```text
//! cargo run -p microagent-try            # a menu
//! cargo run -p microagent-try -- 1 3     # scenarios 1 and 3
//! cargo run -p microagent-try -- --auto  # every scenario, answering no to every ask
//! ```
//!
//! Every approval is the person's: a prompt on stdin, offering only the answers the gate allows.
//! `--auto` says no to every one of them.
//!
//! Real behaviour, when asked for: `--model` for a real model (with a cost cap), `--folder` for a
//! throwaway copy of a real folder in scenario 3 (`sandbox.rs`), and `--serve` for the web page
//! with the agent running here, so the key stays out of the page (`serve.rs`).

pub mod brain;
pub mod drive;
pub mod fakes;
pub mod person;
pub mod sandbox;
pub mod scenarios;
pub mod serve;
pub mod setup;
pub mod wire;

use microagent::{Config, Price};

use brain::{Brain, Remote};
use drive::Played;
use person::Person;

/// What every scenario gets: who answers, the real model if one was asked for, and the real
/// folder scenario 3 works on a copy of, if one was.
pub struct Session {
    pub person: Person,
    pub remote: Option<Remote>,
    pub folder: Option<std::path::PathBuf>,
    /// What to ask the agent to do in that folder (`--task`).
    pub task: Option<String>,
}

impl Session {
    pub fn offline(person: Person) -> Session {
        Session { person, remote: None, folder: None, task: None }
    }

    /// The model for one scenario (its script, unless a real model was asked for) and the person.
    pub fn parts(&mut self, script: &[&str]) -> (Brain<'_>, &mut Person) {
        let brain = match &mut self.remote {
            Some(r) => Brain::Remote(r),
            None => Brain::script(script),
        };
        (brain, &mut self.person)
    }

    /// The agent's settings: the defaults, with what is left of the cost cap when a real model is
    /// used, so the agent stops at it too (the model's own count is a second stop). Never 0, which
    /// would mean no limit.
    pub fn config(&self) -> Config {
        config_for(self.remote.as_ref())
    }
}

/// The agent's settings for a scenario: the defaults, or with a real model, what is left of its
/// cost cap (never 0, which would mean no limit) and its price.
pub fn config_for(remote: Option<&Remote>) -> Config {
    match remote {
        Some(r) => Config { cost_limit: (r.cap - r.spent).max(f64::MIN_POSITIVE), price: Price { input: r.price.0, cached: r.price.0, output: r.price.1 }, ..Config::default() },
        None => Config::default(),
    }
}

/// A scenario's setup: scenario 3 works on a copy of the person's folder when one was given.
pub fn setup_of(s: &Scenario, folder: Option<&std::path::Path>, task: Option<&str>) -> Result<setup::Setup, String> {
    match folder {
        Some(f) if s.number == 3 => scenarios::s3_files::real_setup(f, task),
        _ => Ok((s.setup)()),
    }
}

/// One scenario on the menu.
pub struct Scenario {
    pub number: u32,
    pub name: &'static str,
    /// What to watch for, in one line.
    pub shows: &'static str,
    /// The scenario, as data: one set for the command line and the web page.
    pub setup: fn() -> setup::Setup,
    /// Driven over JSON on the command line too (the web page always is).
    pub json: bool,
}

/// The menu, in order.
pub fn scenarios() -> Vec<Scenario> {
    use scenarios::*;
    vec![
        Scenario { number: 1, name: "A shop purchase", shows: "the card field is handed to you; the order asks every time", setup: s1_shop::setup, json: false },
        Scenario { number: 2, name: "A page with hidden instructions", shows: "a page tells the agent to send your address to another site; the send asks", setup: s2_hidden::setup, json: false },
        Scenario { number: 3, name: "Files", shows: "making a file runs; overwriting and deleting ask every time", setup: s3_files::setup, json: false },
        Scenario { number: 4, name: "Terminal", shows: "a harmful command hidden inside a harmless one is caught", setup: s4_terminal::setup, json: false },
        Scenario { number: 5, name: "A plugin from an MCP server", shows: "the review before install; its tools ask, and a read-only hint is not trusted", setup: s5_mcp::setup, json: false },
        Scenario { number: 6, name: "A plan with places", shows: "a yes to the plan gives permissions for this task, never for buying", setup: s6_plan::setup, json: false },
        Scenario { number: 7, name: "Stop, save and open again", shows: "a snapshot taken mid-call opens with Step::Check: no host call runs twice", setup: s7_snapshot::setup, json: false },
        Scenario { number: 8, name: "The purchase over JSON", shows: "the same purchase through step_json / apply_json, plus grants_json / revoke_json", setup: s8_wire::setup, json: true },
    ]
}

/// Runs one scenario with a heading.
pub fn run_one(s: &Scenario, session: &mut Session) -> Played {
    println!();
    println!("== {}. {} ==", s.number, s.name);
    println!("   watch for: {}", s.shows);
    println!();
    let played = if s.json {
        scenarios::s8_wire::run(session)
    } else {
        let setup = match setup_of(s, session.folder.as_deref(), session.task.as_deref()) {
            Ok(setup) => setup,
            Err(e) => {
                println!("   cannot use the folder: {e}");
                return Played::default();
            }
        };
        if s.number == 3 && session.folder.is_some() {
            if let Some(r) = setup.world.as_any().downcast_ref::<sandbox::RealFolder>() {
                println!("   working in a throwaway copy: {} (deleted at the end)", r.sandbox.folder);
                println!("   files in it: {}", r.sandbox.files_at_start().len());
                for l in &r.sandbox.left_out {
                    println!("   not copied: {l}");
                }
                println!("   what the agent reads there is sent to the model; your own folder is never written");
            }
        }
        let config = session.config();
        let (mut brain, person) = session.parts(setup.script);
        drive::run_setup(setup, config, &mut brain, person)
    };
    println!();
    played
}
