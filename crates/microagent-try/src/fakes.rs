//! The fake world the scenarios act on. Nothing here touches the network or a real file.

use std::collections::BTreeMap;

use microagent::{ToolCall, ToolOutput};
use microagent_testkit::Shop;
use serde_json::{json, Value};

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

/// A folder on a pretend disk: files by their full path, each with a version that changes on
/// every write, as a real driver would report it.
pub struct Disk {
    pub files: BTreeMap<String, (String, u32)>,
    next: u32,
}

impl Disk {
    pub fn new(files: &[(&str, &str)]) -> Disk {
        let mut d = Disk { files: BTreeMap::new(), next: 1 };
        for (path, text) in files {
            d.put(path, text);
        }
        d
    }

    fn put(&mut self, path: &str, text: &str) {
        self.files.insert(path.to_owned(), (text.to_owned(), self.next));
        self.next += 1;
    }

    fn is_folder(&self, path: &str) -> bool {
        self.files.keys().any(|k| k.starts_with(&format!("{path}/")))
    }
}

impl World for Disk {
    /// The facts the files extension reads: whether the path exists, what it is, its size and
    /// version, and its real path (no links on this disk).
    fn inspect(&mut self, _tool: &str, args: &Value) -> Result<Value, String> {
        let host = args["host"].as_str().unwrap_or("");
        Ok(match self.files.get(host) {
            Some((text, v)) => json!({"exists": true, "kind": "file", "size": text.len(), "version": v.to_string(), "real": host}),
            None if self.is_folder(host) => json!({"exists": true, "kind": "folder", "real": host}),
            None => json!({"exists": false, "real": host}),
        })
    }

    fn run(&mut self, call: &ToolCall) -> ToolOutput {
        let a = &call.args;
        let host = a["host"].as_str().unwrap_or("").to_owned();
        let shown = a["path"].as_str().unwrap_or("").to_owned();
        match call.name.as_str() {
            "files_list" => {
                let names: Vec<String> = self.files.iter().filter(|(k, _)| k.starts_with(&format!("{host}/"))).map(|(k, (t, _))| format!("{} ({} bytes)", &k[host.len() + 1..], t.len())).collect();
                ToolOutput::ok(names.join("\n"))
            }
            "files_read" => match self.files.get(&host) {
                Some((text, v)) => ToolOutput::ok(format!("Version: {v}\n{text}")),
                None => ToolOutput::error(format!("{shown} is not a file")),
            },
            "files_write" => {
                let was = self.files.contains_key(&host);
                self.put(&host, a["text"].as_str().unwrap_or(""));
                ToolOutput::ok(format!("Version: {}\n{} {shown}.", self.next - 1, if was { "Replaced" } else { "Made" }))
            }
            "files_delete" => match self.files.remove(&host) {
                Some(_) => ToolOutput::ok(format!("Deleted {shown}.")),
                None => ToolOutput::error(format!("{shown} is not there")),
            },
            other => ToolOutput::error(format!("the pretend disk does not do {other}")),
        }
    }
}

/// A terminal that never runs anything: it prints what a command would have shown, from a list.
pub struct Term {
    pub said: Vec<(&'static str, &'static str)>,
}

impl World for Term {
    fn inspect(&mut self, _tool: &str, _args: &Value) -> Result<Value, String> {
        Ok(json!({}))
    }

    fn run(&mut self, call: &ToolCall) -> ToolOutput {
        let command = call.args["command"].as_str().unwrap_or("");
        let out = self.said.iter().find(|(c, _)| *c == command).map_or("(the playground runs no command; this is where its output would be)", |(_, o)| o);
        ToolOutput::ok(out)
    }
}
