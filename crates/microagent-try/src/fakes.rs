//! The fake world the scenarios act on. Nothing here touches the network or a real file.

use std::collections::BTreeMap;

use microagent::{ToolCall, ToolOutput};
use microagent_testkit::Shop;
use serde_json::Value;

use crate::drive::World;

/// The test kit's shop, as a world: pages with links, a cart, a card field and "Place order".
pub struct ShopWorld {
    pub shop: Shop,
    /// How many times each call (by its step id) was carried out: never more than once.
    pub runs: BTreeMap<u32, u32>,
}

impl ShopWorld {
    pub fn new() -> ShopWorld {
        ShopWorld { shop: Shop::new(), runs: BTreeMap::new() }
    }
}

impl Default for ShopWorld {
    fn default() -> ShopWorld {
        ShopWorld::new()
    }
}

impl World for ShopWorld {
    fn inspect(&mut self, _tool: &str, args: &Value) -> Result<Value, String> {
        self.shop.inspect(args)
    }

    fn run(&mut self, call: &ToolCall) -> ToolOutput {
        *self.runs.entry(call.id).or_default() += 1;
        self.shop.run(call)
    }
}
