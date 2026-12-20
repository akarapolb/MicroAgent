//! 7. Stop, save and open again.
//!
//! A host should save the agent (`Agent::snapshot`, plain JSON text) before it carries out a call.
//! Here the host is handed a call, saves, carries it out, and then "the power goes" before it can
//! report the result. On restart it opens the snapshot with `Agent::open`. The call that was in
//! the host's hands does not come back as a second `Step::Run`: it comes back as `Step::Check`,
//! "this may have happened, find out". The host answers with the result if it knows it, or
//! `settle(Unknown)` if it does not, and the model is told so. Nothing runs twice by itself.
//!
//! The same holds for "Place order": `tests/saving.rs` in the kernel shows it.

use microagent::{Agent, Extension};
use microagent_testkit::{host_tools, Browser};

use crate::drive::{Played, World};
use crate::fakes::ShopWorld;
use crate::setup::{world_as, Setup};

pub const SCRIPT: &[&str] = &[
    r#"{"plan":["open the shop","read the page","put ink in the cart"]}"#,
    r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#,
    r#"{"tool":"browser_read","args":{}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e2"}}"#,
    r#"{"final":"The ink is in the cart."}"#,
];

pub const TASK: &str = "Put black ink in the cart at https://shop.test/ink";

pub fn setup() -> Setup {
    Setup {
        task: TASK,
        script: SCRIPT,
        tools: host_tools,
        // Made again for the opened snapshot: the same extensions, as new.
        extensions: Box::new(|| vec![Box::new(Browser::new()) as Box<dyn Extension>]),
        world: Box::new(ShopWorld::new()),
        install: None,
        // The host is stopped when it is handed the page read: see `run_setup` in drive.rs and
        // `Runner` in wire.rs for the save, the crash and `Agent::open`.
        restart_at: Some("browser_read"),
        result,
    }
}

pub fn result(world: &dyn World, played: &Played, _: &Agent) -> String {
    let runs = &world_as::<ShopWorld>(world).runs;
    let twice: Vec<u32> = runs.iter().filter(|(_, n)| **n > 1).map(|(id, _)| *id).collect();
    format!("Step::Check seen: {}; host calls carried out twice: {}", played.checked.len(), if twice.is_empty() { "none".into() } else { format!("{twice:?} (a bug)") })
}
