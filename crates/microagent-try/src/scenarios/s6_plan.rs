//! 6. A plan with places.
//!
//! Beside its steps, the model's plan names where it will work and how ("places"). The host
//! shows them with the plan. A yes to both turns each into a permission for this task, as if the
//! person had said "task" at the first ask there. So opening the shop and clicking around ask
//! nothing. What a plan can never cover: buying (the plan asks for it, and it is dropped),
//! sending, deleting, overwriting, signing and secrets. "Place order" still asks every time.
//!
//! Answer `s` (the steps only) at the plan to see the difference: then every click asks.

use microagent::{Agent, Extension};
use microagent_testkit::{host_tools, Browser};

use crate::drive::{Played, World};
use crate::fakes::ShopWorld;
use crate::setup::{world_as, Setup};

pub const SCRIPT: &[&str] = &[
    r#"{"plan":["open the shop","put ink in the cart","place the order"],"places":[{"tool":"browser_open","place":"https://shop.test","effects":["act"]},{"tool":"browser_click","place":"https://shop.test/ink","effects":["act","buy"]}]}"#,
    r#"{"tool":"browser_open","args":{"url":"https://shop.test"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e1"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e2"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e6"}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
    r#"{"final":"Ordered the ink."}"#,
];

pub const TASK: &str = "Order black ink at https://shop.test";

pub fn setup() -> Setup {
    Setup {
        task: TASK,
        script: SCRIPT,
        tools: host_tools,
        extensions: Box::new(|| vec![Box::new(Browser::new()) as Box<dyn Extension>]),
        world: Box::new(ShopWorld::new()),
        install: None,
        restart_at: None,
        result,
    }
}

pub fn result(world: &dyn World, played: &Played, agent: &Agent) -> String {
    let shop = &world_as::<ShopWorld>(world).shop;
    format!("asked {} time(s); in the cart: {}; ordered: {}; permissions left after the task: {}", played.asked.len(), shop.cart, shop.ordered, agent.grants().len())
}
