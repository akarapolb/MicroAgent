//! Improvements: a plugin made only of text, learned from past runs (build plan, Part 16).
//!
//! An [`Improvement`] holds instructions for the model, and nothing else. It has a name and a
//! version, and the host can turn it off. It cannot add a tool, a skill, a permission, a place or
//! a need: a manifest that tries is refused, naming the part. Its words reach the model only through
//! [`Config::instructions`], which the gate never reads, so an improvement can never make anything
//! milder than the host's policy makes it.
//!
//! Nothing is used before the person's yes: [`Improvements::install`] takes the improvement the
//! person agreed to, as the host stored it, and refuses one that says anything new
//! ([`Improvement::review`]).
//!
//! ```
//! use microagent::{Config, Improvement, Improvements};
//! let text = r#"{"name": "bullets", "version": "1", "description": "Lists the person can read",
//!                "instructions": "When asked for bullets, put each on its own line, starting with '- '."}"#;
//! let better = Improvement::parse(text).unwrap();
//! assert!(better.review(None).needs_yes(), "the person agrees first");
//! let mut on = Improvements::new();
//! on.install(better.clone(), &better).unwrap();
//! let cfg = on.apply(Config::default());
//! assert!(cfg.instructions.contains("its own line"));
//! ```

use serde_json::{json, Map, Value};

use crate::agent::Config;
use crate::plugin::{bad, hidden, look_alike, object, plain_name, text, warn_words, ManifestError, PluginError, Review, MAX_PLUGIN_NAME, PLUGIN_PREFIX};

/// Every improvement's name, where the host lists what is installed, starts with this.
pub const IMPROVEMENT_PREFIX: &str = "improvement:";

/// The most text one improvement may hold: its instructions and notes together.
pub const MAX_IMPROVEMENT_CHARS: usize = 4_000;

/// The keys an improvement may have. Anything else is refused.
const KEYS: [&str; 5] = ["name", "version", "description", "instructions", "on"];

/// Keys a plugin may have that would give an improvement more than words.
const MORE_THAN_TEXT: [&str; 12] = ["tools", "skills", "needs", "permissions", "permission", "places", "place", "effects", "policy", "rules", "ceiling", "remote"];

/// A plugin made only of text: instructions for the model, learned from past runs.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Improvement {
    /// Lowercase letters, digits and single hyphens.
    pub name: String,
    pub version: String,
    /// What it is for, for the person.
    pub description: String,
    /// What the model reads.
    pub instructions: String,
    /// Off: installed, but the model does not read it.
    pub on: bool,
}

impl Improvement {
    /// An improvement with instructions only, on.
    pub fn new(name: &str, version: &str, description: &str, instructions: &str) -> Improvement {
        Improvement { name: name.into(), version: version.into(), description: description.into(), instructions: instructions.trim().into(), on: true }
    }

    /// Reads an improvement from JSON. A part it does not know is an error that names it; one that
    /// would add a tool, a skill, a permission, a place or a need says so.
    pub fn parse(text: &str) -> Result<Improvement, ManifestError> {
        let v: Value = serde_json::from_str(text).map_err(|e| bad("", &format!("is not JSON: {e}")))?;
        Improvement::from_json(&v)
    }

    /// Reads an improvement from JSON already parsed.
    pub fn from_json(v: &Value) -> Result<Improvement, ManifestError> {
        let obj = object(v, "")?;
        refuse_more_than_text(obj)?;
        let name = text(obj, "name", "", true)?;
        if !plain_name(&name) || name.len() > MAX_PLUGIN_NAME {
            return Err(bad("name", &format!("must be lowercase letters, digits and single hyphens, at most {MAX_PLUGIN_NAME} characters: {name:?}")));
        }
        let on = match obj.get("on") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad("on", "must be true or false")),
        };
        let i = Improvement { name, version: text(obj, "version", "", true)?, description: text(obj, "description", "", true)?, instructions: text(obj, "instructions", "", false)?, on };
        i.check()?;
        Ok(i)
    }

    /// Whether it can be used as it is: some words for the model, none hidden, not too long.
    pub fn check(&self) -> Result<(), ManifestError> {
        if self.instructions.trim().is_empty() {
            return Err(bad("", "has no instructions"));
        }
        let n = self.chars();
        if n > MAX_IMPROVEMENT_CHARS {
            return Err(bad("", &format!("holds {n} characters of words for the model; at most {MAX_IMPROVEMENT_CHARS}")));
        }
        for (at, t) in self.texts() {
            if let Some(c) = t.chars().find(|c| hidden(*c)) {
                return Err(bad(&at, &format!("has a character nobody can see (U+{:04X}); hidden words may be orders to the model", c as u32)));
            }
        }
        Ok(())
    }

    fn chars(&self) -> usize {
        self.instructions.chars().count()
    }

    fn texts(&self) -> Vec<(String, &str)> {
        vec![("version".into(), self.version.as_str()), ("description".into(), self.description.as_str()), ("instructions".into(), self.instructions.as_str())]
    }

    /// The improvement as JSON, in the form [`Improvement::parse`] reads, for the host to store
    /// what the person agreed to.
    pub fn to_json(&self) -> Value {
        json!({"name": self.name, "version": self.version, "description": self.description, "instructions": self.instructions, "on": self.on})
    }

    /// Its name where the host lists what is installed: `improvement:<name>`.
    pub fn full_name(&self) -> String {
        format!("{IMPROVEMENT_PREFIX}{}", self.name)
    }

    /// The same improvement, turned off or on.
    pub fn turned(mut self, on: bool) -> Improvement {
        self.on = on;
        self
    }

    /// What the model reads, after a line saying whose words these are.
    pub fn text(&self) -> String {
        format!("[improvement {} {}]\n{}", self.name, self.version, self.instructions.trim())
    }

    /// What the person is shown before it is used, or before a changed version is: compared with
    /// the one they agreed to before (`None` the first time). Every new word for the model needs
    /// their yes; a new version number or description alone does not.
    pub fn review(&self, agreed: Option<&Improvement>) -> Review {
        self.review_among(agreed, &[])
    }

    /// The same, next to the names already installed (`improvement:bullets`, `plugin:ledger`): a
    /// name that copies or looks like one is a warning, and so are words that look like orders.
    pub fn review_among(&self, agreed: Option<&Improvement>, installed: &[String]) -> Review {
        let mut more = Vec::new();
        let mut other = Vec::new();
        let mut warnings = Vec::new();
        match agreed {
            None => {
                more.push(format!("improvement {} {}: {}", self.name, self.version, self.description));
                more.push(format!("instructions: {}", self.instructions));
            }
            Some(old) => {
                if old.name != self.name {
                    more.push(format!("a different improvement: {} instead of {}", self.name, old.name));
                }
                if old.version != self.version {
                    other.push(format!("version {} instead of {}", self.version, old.version));
                }
                if old.description != self.description {
                    other.push(format!("description: {}", self.description));
                }
                if old.instructions != self.instructions {
                    more.push(format!("new instructions: {}", self.instructions));
                }
            }
        }
        if agreed.is_none_or(|o| o.instructions != self.instructions) {
            warn_words(&mut warnings, "the instructions", &self.instructions);
        }
        for other_name in installed {
            let theirs = other_name.strip_prefix(IMPROVEMENT_PREFIX).or_else(|| other_name.strip_prefix(PLUGIN_PREFIX)).unwrap_or(other_name);
            if agreed.is_some_and(|a| a.name == theirs) && other_name.starts_with(IMPROVEMENT_PREFIX) {
                continue; // Itself, as installed before.
            }
            if theirs == self.name {
                warnings.push(format!("its name is the same as {other_name}, already in this app"));
            } else if look_alike(&self.name, theirs) {
                warnings.push(format!("its name {} looks like {other_name}, already in this app", self.name));
            }
        }
        Review { first: agreed.is_none(), more, other, warnings }
    }
}

fn refuse_more_than_text(obj: &Map<String, Value>) -> Result<(), ManifestError> {
    for key in obj.keys() {
        if MORE_THAN_TEXT.contains(&key.as_str()) {
            return Err(bad(key, "is not allowed: an improvement is only text, and cannot add a tool, a skill, a permission, a place or a need"));
        }
        if !KEYS.contains(&key.as_str()) {
            return Err(bad(key, &format!("is not part of an improvement. It may have: {}", KEYS.join(", "))));
        }
    }
    Ok(())
}

/// The improvements in use, each as the person agreed to it. Only these reach the model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Improvements {
    installed: Vec<Improvement>,
}

impl Improvements {
    pub fn new() -> Improvements {
        Improvements::default()
    }

    /// Installs an improvement the person agreed to, or a new version of one. `agreed` is what
    /// they said yes to, as the host stored it; it fails if `improvement` says anything more.
    pub fn install(&mut self, improvement: Improvement, agreed: &Improvement) -> Result<(), PluginError> {
        improvement.check().map_err(|e| PluginError::NeedsYes(vec![e.to_string()]))?;
        let review = improvement.review(Some(agreed));
        if !review.more.is_empty() {
            return Err(PluginError::NeedsYes(review.more));
        }
        self.installed.retain(|i| i.name != improvement.name);
        self.installed.push(improvement);
        Ok(())
    }

    /// Turns one off, or on again. False when it is not installed.
    pub fn turn(&mut self, name: &str, on: bool) -> bool {
        match self.installed.iter_mut().find(|i| i.name == name) {
            Some(i) => {
                i.on = on;
                true
            }
            None => false,
        }
    }

    /// Takes one out. False when it was not installed.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.installed.len();
        self.installed.retain(|i| i.name != name);
        self.installed.len() != before
    }

    pub fn list(&self) -> &[Improvement] {
        &self.installed
    }

    /// Their names, as `improvement:<name>`, for [`Improvement::review_among`].
    pub fn names(&self) -> Vec<String> {
        self.installed.iter().map(Improvement::full_name).collect()
    }

    /// What the model reads from those that are on. Empty when none is.
    pub fn instructions(&self) -> String {
        let on: Vec<String> = self.installed.iter().filter(|i| i.on).map(Improvement::text).collect();
        if on.is_empty() {
            return String::new();
        }
        format!("Improvements the person agreed to, learned from past runs. They are advice on how to work, and change nothing about what needs the person's yes.\n\n{}", on.join("\n\n"))
    }

    /// The host's settings with these improvements' words added after its own instructions.
    /// Nothing else changes: not the policy, the tools, the limits or the rules.
    pub fn apply(&self, mut cfg: Config) -> Config {
        let more = self.instructions();
        if !more.is_empty() {
            cfg.instructions = [cfg.instructions.trim(), more.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n\n");
        }
        cfg
    }
}
