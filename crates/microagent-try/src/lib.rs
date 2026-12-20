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

pub mod brain;
pub mod drive;
pub mod fakes;
pub mod person;
pub mod scenarios;
pub mod setup;
pub mod wire;

use microagent::{Config, Price};

use brain::{Brain, Remote};
use drive::Played;
use person::Person;

/// What every scenario gets: who answers, and the real model if one was asked for.
pub struct Session {
    pub person: Person,
    pub remote: Option<Remote>,
}

impl Session {
    pub fn offline(person: Person) -> Session {
        Session { person, remote: None }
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
        match &self.remote {
            Some(r) => Config { cost_limit: (r.cap - r.spent).max(f64::MIN_POSITIVE), price: Price { input: r.price.0, cached: r.price.0, output: r.price.1 }, ..Config::default() },
            None => Config::default(),
        }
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
        let setup = (s.setup)();
        let config = session.config();
        let (mut brain, person) = session.parts(setup.script);
        drive::run_setup(setup, config, &mut brain, person)
    };
    println!();
    played
}
