//! The playground in a web page. The scenarios, the scripted model and the fake world are the
//! ones the command line runs (`microagent-try`), compiled to WebAssembly; the page drives each one
//! through `step_json` and `apply_json`, with `wire::Runner` playing the host's side for every
//! step that needs no person.
//!
//! Offline only: there is no real model here, so no key ever sits in a page. For a real model,
//! `microagent-try --serve` serves the same page and runs the agent in its own process.

use microagent::Config;
use microagent_try::brain::Brain;
use microagent_try::scenarios;
use microagent_try::wire::Runner;
use serde_json::json;
use wasm_bindgen::prelude::*;

/// The menu, as JSON: `[{"number", "name", "shows", "json"}]`.
#[wasm_bindgen]
pub fn scenario_list() -> String {
    let list: Vec<_> = scenarios().iter().map(|s| json!({"number": s.number, "name": s.name, "shows": s.shows, "json": s.json})).collect();
    serde_json::Value::from(list).to_string()
}

/// One scenario, from its start to its end. Every method returns the runner's view as JSON:
/// `{"log": [...], "waiting": msg or null, "grants": [...], "done": bool, "result": text or null}`,
/// and `"error"` when an answer was refused (nothing changed then).
#[wasm_bindgen]
pub struct Playground {
    runner: Runner<'static>,
}

#[wasm_bindgen]
impl Playground {
    #[wasm_bindgen(constructor)]
    pub fn new(number: u32) -> Result<Playground, JsError> {
        let list = scenarios();
        let s = list.iter().find(|s| s.number == number).ok_or_else(|| JsError::new(&format!("no scenario {number}")))?;
        let setup = (s.setup)();
        let brain = Brain::script(setup.script);
        Ok(Playground { runner: Runner::new(setup, Config::default(), brain) })
    }

    pub fn start(&mut self) -> String {
        self.runner.start().to_string()
    }

    /// The person's answer to the waiting message: an `apply_json` answer, or
    /// `{"do":"install","yes":..}` for a plugin's install.
    pub fn answer(&mut self, answer: &str) -> String {
        self.runner.answer(answer).to_string()
    }

    /// Takes back one permission from `grants`, through `revoke_json`.
    pub fn revoke(&mut self, permission: &str) -> String {
        self.runner.revoke(permission).to_string()
    }
}
