//! 1. A shop purchase.
//!
//! The agent buys ink in a fake shop. Watch three things:
//! - Opening the shop and clicking around ask once; "task" covers the rest of this shop.
//! - The card number field is a secret: the gate hands it to the person. The agent never types it.
//! - "Place order" buys, so it asks every time, with the total shown, and only "once" or "no".

use microagent::{Agent, Rules};
use microagent_testkit::{host_tools, Browser};

use crate::drive::{line, play, Played};
use crate::fakes::ShopWorld;
use crate::Session;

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

pub fn run(session: &mut Session) -> Played {
    // The browser extension judges each call; the host's own tools sit beside it.
    let mut agent = Agent::new(session.config(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).expect("the names are free");
    let mut world = ShopWorld::new();
    let (mut brain, person) = session.parts(SCRIPT);
    let played = play(&mut agent, TASK, &mut world, &mut brain, person);

    let card_typed = world.shop.typed.iter().any(|(r, _)| r == "e4");
    line("result", &format!("order placed: {}; card number typed by the agent: {}", world.shop.ordered, if card_typed { "YES (a bug)" } else { "never" }));
    played
}
