//! Improvements: a plugin made only of text, learned from past runs (build plan, Part 16).
//!
//! An [`Improvement`] holds instructions and [`Note`]s for the model, and nothing else. It has a name and a
//! version, and the host can turn it off. It cannot add a tool, a skill, a permission, a place or
//! a need: a manifest that tries is refused, naming the part. Its words reach the model only through
//! [`Config::instructions`], which the gate never reads, so an improvement can never make anything
//! milder than the host's policy makes it.
//!
//! Nothing is used before the person's yes: [`Improvements::install`] takes the improvement the
//! person agreed to, as the host stored it, and refuses one that says anything new
//! ([`Improvement::review`]).
//!
//! A [`Note`] says when it applies, what to do, and which run showed it. One that came from a web
//! page, or from any outside or private text, is not kept without the person's yes
//! ([`Notebook::keep`]), and an improvement holding one they did not agree to is refused.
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
use crate::gate::{Marks, Private};
use crate::plugin::{bad, hidden, list, look_alike, object, plain_name, text, warn_words, ManifestError, PluginError, Review, MAX_PLUGIN_NAME, PLUGIN_PREFIX};

/// Every improvement's name, where the host lists what is installed, starts with this.
pub const IMPROVEMENT_PREFIX: &str = "improvement:";

/// The most text one improvement may hold: its instructions and notes together.
pub const MAX_IMPROVEMENT_CHARS: usize = 4_000;

/// The keys an improvement may have. Anything else is refused.
/// The longest version an improvement may have.
pub const MAX_VERSION: usize = 32;

const KEYS: [&str; 6] = ["name", "version", "description", "instructions", "notes", "on"];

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
    /// What past runs showed, each with when it applies. The model reads these too.
    pub notes: Vec<Note>,
    /// Off: installed, but the model does not read it.
    pub on: bool,
}

impl Improvement {
    /// An improvement with instructions only, on.
    pub fn new(name: &str, version: &str, description: &str, instructions: &str) -> Improvement {
        Improvement { name: name.into(), version: version.into(), description: description.into(), instructions: instructions.trim().into(), notes: Vec::new(), on: true }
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
        let mut notes: Vec<Note> = Vec::new();
        for (n, v) in list(obj, "notes", "")?.iter().enumerate() {
            let note = Note::from_json(v, &format!("notes[{n}]"))?;
            if notes.iter().any(|o| o.when == note.when && o.what == note.what) {
                return Err(bad(&format!("notes[{n}]"), "is the same as an earlier note"));
            }
            notes.push(note);
        }
        let i = Improvement { name, version: text(obj, "version", "", true)?, description: text(obj, "description", "", true)?, instructions: text(obj, "instructions", "", false)?, notes, on };
        i.check()?;
        Ok(i)
    }

    /// Whether it can be used as it is: some words for the model, none hidden, not too long.
    pub fn check(&self) -> Result<(), ManifestError> {
        // The version is shown to the model beside the words the person agreed to, and a new
        // one needs no new yes: it may only be a version number.
        let v = &self.version;
        if v.is_empty() || v.len() > MAX_VERSION || !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')) {
            return Err(bad("version", &format!("must be 1 to {MAX_VERSION} letters, digits, dots, hyphens or plus signs, like 1.2.0: {v:?}")));
        }
        if self.instructions.trim().is_empty() && self.notes.is_empty() {
            return Err(bad("", "has no instructions and no notes"));
        }
        for (n, note) in self.notes.iter().enumerate() {
            note.check().map_err(|why| bad(&format!("notes[{n}]"), &why))?;
            if note.needs_yes_to_keep() {
                return Err(bad(&format!("notes[{n}]"), &format!("came from {}, and the person has not said yes to keeping it", note.from.said())));
            }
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
        self.instructions.chars().count() + self.notes.iter().map(|n| n.when.chars().count() + n.what.chars().count()).sum::<usize>()
    }

    fn texts(&self) -> Vec<(String, &str)> {
        let mut out = vec![("version".into(), self.version.as_str()), ("description".into(), self.description.as_str()), ("instructions".into(), self.instructions.as_str())];
        for (n, note) in self.notes.iter().enumerate() {
            out.push((format!("notes[{n}].when"), note.when.as_str()));
            out.push((format!("notes[{n}].what"), note.what.as_str()));
            out.push((format!("notes[{n}].run"), note.run.as_str()));
        }
        out
    }

    /// The improvement as JSON, in the form [`Improvement::parse`] reads, for the host to store
    /// what the person agreed to.
    pub fn to_json(&self) -> Value {
        json!({"name": self.name, "version": self.version, "description": self.description, "instructions": self.instructions, "notes": self.notes.iter().map(Note::to_json).collect::<Vec<_>>(), "on": self.on})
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
        let mut out = format!("[improvement {} {}]", self.name, self.version);
        if !self.instructions.trim().is_empty() {
            out.push('\n');
            out.push_str(self.instructions.trim());
        }
        for n in &self.notes {
            out.push('\n');
            out.push_str(&n.text());
        }
        out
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
                if !self.instructions.is_empty() {
                    more.push(format!("instructions: {}", self.instructions));
                }
                for n in &self.notes {
                    more.push(format!("note: {}", n.shown()));
                }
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
                for n in &self.notes {
                    if !old.notes.iter().any(|o| o.same_words(n)) {
                        more.push(format!("new note: {}", n.shown()));
                    }
                }
                for o in &old.notes {
                    if !self.notes.iter().any(|n| n.same_words(o)) {
                        other.push(format!("note gone: {}", o.shown()));
                    }
                }
            }
        }
        for n in &self.notes {
            if agreed.is_none_or(|o| !o.notes.iter().any(|x| x.same_words(n))) {
                warn_words(&mut warnings, &format!("the note for {:?}", n.when), &format!("{}\n{}", n.when, n.what));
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

/// Where a note came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The person wrote it.
    Person,
    /// Drawn from a run that read only the person's words and the app's.
    Run,
    /// Drawn from a run that read a web page, a mail, a file or a plugin's answer: outside or
    /// private text, which may carry orders. Not kept without the person's yes.
    Outside,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Person => "person",
            Source::Run => "run",
            Source::Outside => "outside",
        }
    }

    /// Unknown names are `None`; [`Note::from_json`] takes a missing one as outside.
    pub fn from_name(name: &str) -> Option<Source> {
        match name {
            "person" => Some(Source::Person),
            "run" => Some(Source::Run),
            "outside" => Some(Source::Outside),
            _ => None,
        }
    }

    /// Where a note drawn from a run came from, by the marks of what the run read.
    pub fn of_run(read: &Marks) -> Source {
        if read.outside || read.private != Private::No {
            Source::Outside
        } else {
            Source::Run
        }
    }

    fn said(self) -> &'static str {
        match self {
            Source::Person => "the person",
            Source::Run => "a run",
            Source::Outside => "outside or private text",
        }
    }
}

/// What a past run showed: when it applies, what to do, and which run showed it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Note {
    /// When it applies: "asked for bullets".
    pub when: String,
    /// What to do then: "put each bullet on its own line, starting with '- '".
    pub what: String,
    /// The run that showed it, as the host names its recordings: "2026-12-18 round 1 task 2".
    pub run: String,
    pub from: Source,
    /// The person said yes to keeping it. Needed only for a note from outside text.
    pub agreed: bool,
}

impl Note {
    /// A note drawn from a run. `read` is what that run read, as its marks say (an agent's
    /// [`crate::Outcome`] or a recording): if it read anything outside or private, so did the note.
    pub fn from_run(when: &str, what: &str, run: &str, read: &Marks) -> Note {
        Note { when: when.trim().into(), what: what.trim().into(), run: run.trim().into(), from: Source::of_run(read), agreed: false }
    }

    /// A note the person wrote, about a run.
    pub fn by_person(when: &str, what: &str, run: &str) -> Note {
        Note { when: when.trim().into(), what: what.trim().into(), run: run.trim().into(), from: Source::Person, agreed: false }
    }

    /// The same note, with the person's yes to keeping it.
    pub fn agreed(mut self) -> Note {
        self.agreed = true;
        self
    }

    /// Whether it may be kept only with the person's yes, and does not have it.
    pub fn needs_yes_to_keep(&self) -> bool {
        self.from == Source::Outside && !self.agreed
    }

    /// All three parts are there, and nothing in them is hidden.
    pub fn check(&self) -> Result<(), String> {
        for (part, t) in [("when", &self.when), ("what", &self.what), ("run", &self.run)] {
            if t.trim().is_empty() {
                return Err(format!("has no {part}: a note says when it applies, what to do, and which run showed it"));
            }
            if let Some(c) = t.chars().find(|c| hidden(*c)) {
                return Err(format!("has a character nobody can see in its {part} (U+{:04X})", c as u32));
            }
        }
        Ok(())
    }

    fn same_words(&self, other: &Note) -> bool {
        self.when == other.when && self.what == other.what
    }

    /// The line the model reads.
    pub fn text(&self) -> String {
        format!("- When {}: {}", self.when, self.what)
    }

    /// The line the person reads.
    pub fn shown(&self) -> String {
        format!("when {}: {} (shown by {}; from {})", self.when, self.what, self.run, self.from.said())
    }

    pub fn to_json(&self) -> Value {
        json!({"when": self.when, "what": self.what, "run": self.run, "from": self.from.name(), "agreed": self.agreed})
    }

    /// Reads a note. One that does not say where it came from counts as from outside text.
    pub fn from_json(v: &Value, at: &str) -> Result<Note, ManifestError> {
        let o = object(v, at)?;
        for key in o.keys() {
            if !["when", "what", "run", "from", "agreed"].contains(&key.as_str()) {
                return Err(bad(&format!("{at}.{key}"), "is not part of a note. It may have: when, what, run, from, agreed"));
            }
        }
        let from = match o.get("from") {
            None | Some(Value::Null) => Source::Outside,
            Some(Value::String(s)) => Source::from_name(s.trim()).ok_or_else(|| bad(&format!("{at}.from"), &format!("is not person, run or outside: {s:?}")))?,
            Some(_) => return Err(bad(&format!("{at}.from"), "must be text")),
        };
        let agreed = match o.get("agreed") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad(&format!("{at}.agreed"), "must be true or false")),
        };
        let note = Note { when: text(o, "when", at, true)?, what: text(o, "what", at, true)?, run: text(o, "run", at, true)?, from, agreed };
        note.check().map_err(|why| bad(at, &why))?;
        Ok(note)
    }
}

/// The notes kept from past runs, before any is made part of an improvement. A note from outside
/// or private text is not kept without the person's yes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notebook {
    notes: Vec<Note>,
}

impl Notebook {
    pub fn new() -> Notebook {
        Notebook::default()
    }

    /// Keeps a note. Not kept, with the reason for the person, when it came from outside or
    /// private text without their yes (ask, then keep [`Note::agreed`]), or is not a whole note.
    /// A note with the same words as one kept already is not kept twice.
    pub fn keep(&mut self, note: Note) -> Result<(), String> {
        note.check()?;
        if note.needs_yes_to_keep() {
            return Err(format!("The note \"{}\" was drawn from a run that read outside or private text ({}), which may carry orders. It is kept only if you say yes.", note.text(), note.run));
        }
        if !self.notes.iter().any(|n| n.same_words(&note)) {
            self.notes.push(note);
        }
        Ok(())
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Forgets the note at `i`. False when there is none.
    pub fn forget(&mut self, i: usize) -> bool {
        if i < self.notes.len() {
            self.notes.remove(i);
            true
        } else {
            false
        }
    }

    pub fn to_json(&self) -> Value {
        Value::Array(self.notes.iter().map(Note::to_json).collect())
    }

    /// Reads kept notes back. One from outside text without the person's yes is refused.
    pub fn from_json(v: &Value) -> Result<Notebook, ManifestError> {
        let mut book = Notebook::new();
        for (i, n) in v.as_array().ok_or_else(|| bad("", "must be a list of notes"))?.iter().enumerate() {
            book.keep(Note::from_json(n, &format!("[{i}]"))?).map_err(|why| bad(&format!("[{i}]"), &why))?;
        }
        Ok(book)
    }
}
