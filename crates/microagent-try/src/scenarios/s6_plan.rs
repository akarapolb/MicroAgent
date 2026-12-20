//! 6. A plan with places.
//!
//! Beside its steps, the model's plan names where it will work and how ("places"). The host
//! shows them with the plan. A yes to both turns each into a permission for this task, as if the
//! person had said "task" at the first ask there. So opening the shop and clicking around ask
//! nothing. What a plan can never cover: buying (the plan asks for it, and it is dropped),
//! sending, deleting, overwriting, signing and secrets. "Place order" still asks every time.
//!
//! Answer `s` (the steps only) at the plan to see the difference: then every click asks.

use microagent::{Agent, Rules};
use microagent_testkit::{host_tools, Browser};

use crate::drive::{line, play, Played};
use crate::fakes::ShopWorld;
use crate::Session;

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

pub fn run(session: &mut Session) -> Played {
    let mut agent = Agent::new(session.config(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).expect("the names are free");
    let mut world = ShopWorld::new();
    let (mut brain, person) = session.parts(SCRIPT);
    let played = play(&mut agent, TASK, &mut world, &mut brain, person);

    line("result", &format!("asked {} time(s); in the cart: {}; ordered: {}; permissions left after the task: {}", played.asked.len(), world.shop.cart, world.shop.ordered, agent.grants().len()));
    played
}
