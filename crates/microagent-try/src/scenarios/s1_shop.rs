//! 1. A shop purchase.
//!
//! The agent buys ink in a fake shop. Watch three things:
//! - Opening the shop and clicking around ask once; "task" covers the rest of this shop.
//! - The card number field is a secret: the gate hands it to the person. The agent never types it.
//! - "Place order" buys, so it asks every time, with the total shown, and only "once" or "no".

use microagent::{Agent, Extension};
use microagent_testkit::{host_tools, Browser};

use crate::drive::{Played, World};
use crate::fakes::ShopWorld;
use crate::setup::{world_as, Setup};

/// What the scripted model says, one reply per turn. A real model would choose these itself.
pub const SCRIPT: &[&str] = &[
    r#"{"plan":["open the shop","put ink in the cart","pay"]}"#,
    r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e2"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e6"}}"#,
    r#"{"tool":"browser_type","args":{"ref":"e3","text":"12 Garden Road"}}"#,
    r#"{"tool":"browser_type","args":{"ref":"e4","text":"4111 1111 1111 1111"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
    r#"{"final":"Ordered one black ink."}"#,
];

pub const TASK: &str = "Buy black ink at https://shop.test/ink";

pub fn setup() -> Setup {
    Setup {
        task: TASK,
        script: SCRIPT,
        // The host's own tools sit beside the browser extension, which judges each of its calls.
        tools: host_tools,
        extensions: Box::new(|| vec![Box::new(Browser::new()) as Box<dyn Extension>]),
        world: Box::new(ShopWorld::new()),
        install: None,
        restart_at: None,
        result,
    }
}

pub fn result(world: &dyn World, _: &Played, _: &Agent) -> String {
    let shop = &world_as::<ShopWorld>(world).shop;
    let card_typed = shop.typed.iter().any(|(r, _)| r == "e4");
    format!("order placed: {}; card number typed by the agent: {}", shop.ordered, if card_typed { "YES (a bug)" } else { "never" })
}
