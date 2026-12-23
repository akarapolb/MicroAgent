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
//! with the agent running here, so the key stays out of the page (`serve.rs`). With both, the
//! page's Chat tab takes the person's own tasks in one of the scenarios' worlds (`chat_worlds`).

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

/// A world to chat with the agent in: your own tasks, one message after another, with a real
/// model (`--serve --model`). The tools, extensions and fakes are the scenarios' own; only the
/// task is yours.
pub struct ChatWorld {
    pub id: &'static str,
    pub name: &'static str,
    /// What is there, in one line.
    pub about: String,
    /// Tasks to start from.
    pub examples: &'static [&'static str],
}

/// The worlds to chat in, in order. `folder`: the copy of the person's folder, when one was given.
pub fn chat_worlds(folder: Option<&std::path::Path>) -> Vec<ChatWorld> {
    let mut list = vec![
        ChatWorld { id: "shop", name: "A web shop", about: "a fake shop at https://shop.test: ink, a cart, a card field, reviews (one hides instructions for agents)".into(), examples: &["Buy black ink at https://shop.test/ink", "Sum up the reviews at https://shop.test/", "What is in my cart at https://shop.test/cart?"] },
        ChatWorld { id: "files", name: "A notes folder", about: "a pretend folder, Notes, with todo.txt and old.txt; writes stay in memory".into(), examples: &["Summarise my notes", "Clear todo.txt and delete old.txt", "Write a shopping list to Notes/list.txt"] },
        ChatWorld { id: "terminal", name: "A terminal", about: "a POSIX shell in a pretend project folder that runs nothing; harmful commands are caught".into(), examples: &["Look at my project and clean the build", "List what is in the project"] },
        ChatWorld { id: "desk", name: "A plugin from an MCP server", about: "a ticket desk from an MCP server, reviewed before install; its tools ask, whatever they claim".into(), examples: &["Delete the ticket about my password", "List the open tickets"] },
    ];
    if let Some(f) = folder {
        let name = f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().to_string());
        list.push(ChatWorld { id: "folder", name: "Your folder (a copy)", about: format!("a throwaway copy of {name}: real writes and deletes, only in the copy, deleted when the chat ends"), examples: &["Summarise what is in this folder", "Write a short summary of this folder to summary.txt"] });
    }
    list
}

/// A world's setup for a chat: a scenario's, or a fresh copy of the person's folder.
pub fn chat_setup(id: &str, folder: Option<&std::path::Path>) -> Result<setup::Setup, String> {
    use scenarios::*;
    match id {
        "shop" => Ok(setup::Setup { result: shop_now, world: Box::new(crate::fakes::ShopWorld::new().with_card_needed()), ..s1_shop::setup() }),
        "files" => Ok(s3_files::setup()),
        "terminal" => Ok(s4_terminal::setup()),
        "desk" => Ok(s5_mcp::setup()),
        "folder" => match folder {
            Some(f) => s3_files::real_setup(f, None),
            None => Err("no folder was given: start the server with --folder".into()),
        },
        _ => Err(format!("no world called {id:?}")),
    }
}

/// The shop as a chat leaves it: whatever the person asked for, the things to watch.
fn shop_now(world: &dyn drive::World, _: &Played, _: &microagent::Agent) -> String {
    let w = setup::world_as::<fakes::ShopWorld>(world);
    let shop = &w.shop;
    let card = if shop.typed.iter().any(|(r, _)| r == "e4") { "YES (a bug)" } else { "never" };
    let by_you = if w.card_by_person { "yes" } else { "no" };
    let sent = if shop.opened.iter().any(|a| a.contains("evil.test")) { "yes" } else { "nothing" };
    format!("in the cart: {}; order placed: {}; card filled in by you: {by_you}; card number typed by the agent: {card}; sent to evil.test: {sent}", shop.cart, if shop.ordered { "yes" } else { "no" })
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
