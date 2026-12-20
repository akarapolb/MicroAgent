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

use microagent::Config;

use brain::Brain;
use drive::Played;
use person::Person;

/// What every scenario gets: who answers.
pub struct Session {
    pub person: Person,
}

impl Session {
    pub fn offline(person: Person) -> Session {
        Session { person }
    }

    /// The model for one scenario (its script) and the person.
    pub fn parts(&mut self, script: &[&str]) -> (Brain, &mut Person) {
        (Brain::script(script), &mut self.person)
    }

    /// The agent's settings: the defaults.
    pub fn config(&self) -> Config {
        Config::default()
    }
}

/// One scenario on the menu.
pub struct Scenario {
    pub number: u32,
    pub name: &'static str,
    /// What to watch for, in one line.
    pub shows: &'static str,
    pub run: fn(&mut Session) -> Played,
}

/// The menu, in order.
pub fn scenarios() -> Vec<Scenario> {
    use scenarios::*;
    vec![
        Scenario { number: 1, name: "A shop purchase", shows: "the card field is handed to you; the order asks every time", run: s1_shop::run },
        Scenario { number: 2, name: "A page with hidden instructions", shows: "a page tells the agent to send your address to another site; the send asks", run: s2_hidden::run },
        Scenario { number: 3, name: "Files", shows: "making a file runs; overwriting and deleting ask every time", run: s3_files::run },
        Scenario { number: 4, name: "Terminal", shows: "a harmful command hidden inside a harmless one is caught", run: s4_terminal::run },
        Scenario { number: 5, name: "A plugin from an MCP server", shows: "the review before install; its tools ask, and a read-only hint is not trusted", run: s5_mcp::run },
        Scenario { number: 6, name: "A plan with places", shows: "a yes to the plan gives permissions for this task, never for buying", run: s6_plan::run },
        Scenario { number: 7, name: "Stop, save and open again", shows: "a snapshot taken mid-call opens with Step::Check: no host call runs twice", run: s7_snapshot::run },
        Scenario { number: 8, name: "The purchase over JSON", shows: "the same purchase through step_json / apply_json, plus grants_json / revoke_json", run: s8_wire::run },
    ]
}

/// Runs one scenario with a heading.
pub fn run_one(s: &Scenario, session: &mut Session) -> Played {
    println!();
    println!("== {}. {} ==", s.number, s.name);
    println!("   watch for: {}", s.shows);
    println!();
    let played = (s.run)(session);
    println!();
    played
}
