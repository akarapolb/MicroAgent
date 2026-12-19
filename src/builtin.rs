//! The kernel's own extensions: memory, skills and specialists.
//!
//! Each one keeps what it knows and gives its tool, its text for the model, its judgement and its
//! saved state through the [`Extension`] contract, like any other extension. They differ from a
//! host's extensions in two ways only, both kept from before they were extensions:
//!
//! * The kernel holds them itself, under the name `microagent`, and answers their tools itself
//!   (`remember`, `use_skill`, `delegate`). A host cannot install one with
//!   [`crate::Agent::with_extensions`], since `microagent` and those tool names are taken.
//! * Having them does not count as having extensions installed, so a host without extensions
//!   works exactly as before.
//!
//! The old methods ([`crate::Agent::with_memory`], [`crate::Agent::with_skills`],
//! [`crate::Agent::with_specialists`]) set them up, and their fields in a snapshot are where they
//! always were.

use serde_json::{json, Value};

use crate::agent::{DELEGATE, REMEMBER, USE_SKILL};
use crate::extension::{Context, Extension, Info, Proposed};
use crate::gate::{Effect, Judgement};
use crate::recipe::Specialist;
use crate::skill::Skill;
use crate::tool::{Kind, Risk, Tool};

/// The name the kernel's own extensions go by.
pub(crate) const KERNEL: &str = "microagent";

/// The most skills one task may load, and the most of a skill's text given back at once.
pub(crate) const MAX_SKILLS_LOADED: usize = 6;
pub(crate) const MAX_SKILL_GIVEN: usize = 12_000;

/// The most notes shown to the model, and the longest note.
pub(crate) const MAX_NOTES_SHOWN: usize = 20;
pub(crate) const MAX_NOTE_CHARS: usize = 300;

fn info() -> Info {
    Info::new(KERNEL, env!("CARGO_PKG_VERSION"))
}

fn strings(v: &Value, k: &str) -> Vec<String> {
    v[k].as_array().map(|n| n.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// Notes kept between tasks, and the `remember` tool that adds one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    /// Every note: those from earlier tasks, then those kept in this one.
    pub notes: Vec<String>,
    /// The notes kept in this task, for the host to store.
    pub new_notes: Vec<String>,
    /// Whether the model has the `remember` tool.
    pub on: bool,
}

impl Memory {
    pub fn new(notes: Vec<String>) -> Memory {
        Memory { notes, new_notes: Vec::new(), on: true }
    }

    /// Keeps a note.
    pub fn keep(&mut self, note: String) {
        self.notes.push(note.clone());
        self.new_notes.push(note);
    }

    /// The notes from before this agent: one kept during it is already in the history.
    pub fn before(&self) -> &[String] {
        &self.notes[..self.notes.len() - self.new_notes.len().min(self.notes.len())]
    }

    /// The part of the messages that shows these notes, empty when there are none.
    pub fn text(notes: &[String]) -> String {
        if notes.is_empty() {
            return String::new();
        }
        let mut s = String::from("\nRemembered from before (use it where it matters):\n");
        let from = notes.len().saturating_sub(MAX_NOTES_SHOWN);
        for n in &notes[from..] {
            s.push_str(&format!("- {}\n", n.chars().take(MAX_NOTE_CHARS).collect::<String>()));
        }
        s
    }
}

impl Extension for Memory {
    fn info(&self) -> Info {
        info()
    }

    fn tools(&self) -> Vec<Tool> {
        if !self.on {
            return Vec::new();
        }
        vec![Tool::new(REMEMBER, "Keep a short note for future tasks: a lasting fact about the person, their preferences or their files. Not for progress on this task.")
            .arg("note", Kind::Text, "The note, one or two sentences")
            .risk(Risk::Create)
            .validate(|a| {
                let n = a["note"].as_str().unwrap_or("").trim();
                if n.is_empty() { Err("the note is empty".into()) } else { Ok(json!({"note": n.chars().take(MAX_NOTE_CHARS).collect::<String>()})) }
            })]
    }

    /// A note changes every later task: the gate decides when the person sees it first.
    fn judge(&self, call: &Proposed, _facts: &Value, _ctx: &Context) -> Judgement {
        let note = call.args["note"].as_str().unwrap_or("");
        Judgement::new(&format!("Remember for later tasks: {note}"), "memory", &[Effect::Change]).fact("Note", note)
    }

    fn save(&self) -> Value {
        json!({"memory": self.notes, "new_notes": self.new_notes, "memory_on": self.on})
    }

    fn load(&mut self, _saved_by: &str, state: &Value) -> Result<(), String> {
        self.notes = strings(state, "memory");
        self.new_notes = strings(state, "new_notes");
        self.on = state["memory_on"].as_bool().unwrap_or(false);
        Ok(())
    }
}

/// Skills the model may load, the ones it has, and the `use_skill` tool.
#[derive(Clone, Debug, Default)]
pub(crate) struct Skills {
    pub list: Vec<Skill>,
    pub loaded: Vec<String>,
}

impl Skills {
    /// Only the skills that pass [`Skill::check`] are kept.
    /// When two have the same name, the first is kept: a plugin's skill never takes the place of
    /// one the host gave before it.
    pub fn new(list: Vec<Skill>) -> Skills {
        let mut kept: Vec<Skill> = Vec::new();
        for s in list.into_iter().filter(|s| s.check().is_ok()) {
            if !kept.iter().any(|k| k.name == s.name) {
                kept.push(s);
            }
        }
        Skills { list: kept, loaded: Vec::new() }
    }

    /// Whether the skill of that name was written by a plugin.
    pub fn from_plugin(&self, name: &str) -> bool {
        self.list.iter().any(|s| s.name == name && s.body.starts_with(crate::plugin::PLUGIN_SKILL))
    }

    /// The answer to a `use_skill` call. `in_view` says whether a loaded skill's text is still in
    /// front of the model. Returns the answer, and whether the skill was read now.
    pub fn read(&mut self, wanted: &str, in_view: bool) -> (String, bool) {
        match self.list.iter().find(|s| s.name == wanted) {
            None => {
                let names: Vec<&str> = self.list.iter().map(|s| s.name.as_str()).collect();
                (format!("There is no skill called {wanted}. The skills are {}.", names.join(", ")), false)
            }
            Some(_) if self.loaded.iter().any(|n| n == wanted) && in_view => (format!("The skill {wanted} is already loaded; its instructions are above."), false),
            Some(_) if self.loaded.len() >= MAX_SKILLS_LOADED && !self.loaded.iter().any(|n| n == wanted) => {
                (format!("Enough skills are loaded ({MAX_SKILLS_LOADED}); carry on with what you have."), false)
            }
            Some(s) => {
                if !self.loaded.iter().any(|n| n == wanted) {
                    self.loaded.push(wanted.to_owned());
                }
                let body: String = s.body.chars().take(MAX_SKILL_GIVEN).collect();
                (format!("Skill {wanted}:\n{body}{}", if s.body.chars().count() > MAX_SKILL_GIVEN { "\n(cut here)" } else { "" }), true)
            }
        }
    }
}

impl Extension for Skills {
    fn info(&self) -> Info {
        info()
    }

    fn tools(&self) -> Vec<Tool> {
        if self.list.is_empty() {
            return Vec::new();
        }
        vec![Tool::new(USE_SKILL, "Read a skill: instructions for a kind of work, listed below. Load one when its description fits the task, before you start.")
            .arg("name", Kind::Text, "The skill's name")
            .risk(Risk::Read)]
    }

    /// Each skill's name and description; the full text is read when the model asks for it.
    fn guidance(&self) -> String {
        if self.list.is_empty() {
            return String::new();
        }
        let mut s = String::from("Skills you can load with use_skill:\n");
        for k in &self.list {
            s.push_str(&format!("  - {}: {}\n", k.name, k.description.chars().take(400).collect::<String>()));
        }
        s
    }

    fn save(&self) -> Value {
        json!({"loaded": self.loaded})
    }

    fn load(&mut self, _saved_by: &str, state: &Value) -> Result<(), String> {
        self.loaded = strings(state, "loaded");
        Ok(())
    }
}

/// Specialists to hand work to, and the `delegate` tool.
#[derive(Clone, Debug, Default)]
pub(crate) struct Specialists {
    pub list: Vec<Specialist>,
}

impl Specialists {
    pub fn find(&self, name: &str) -> Option<&Specialist> {
        self.list.iter().find(|s| s.name == name)
    }
}

impl Extension for Specialists {
    fn info(&self) -> Info {
        info()
    }

    fn tools(&self) -> Vec<Tool> {
        if self.list.is_empty() {
            return Vec::new();
        }
        let known: Vec<String> = self.list.iter().map(|s| s.name.clone()).collect();
        let list: Vec<String> = self.list.iter().map(|s| format!("{}: {}", s.name, s.help)).collect();
        vec![Tool::new(DELEGATE, &format!("Hand a piece of the work to a specialist, who does it and reports back. Specialists: {}.", list.join("; ")))
            .arg("to", Kind::Text, "The specialist's name")
            .arg("task", Kind::Text, "What to do, in full: the specialist sees only this and the context")
            .opt("context", Kind::Text, "Anything the specialist needs to know")
            .risk(Risk::Read)
            .validate(move |a| {
                let to = a["to"].as_str().unwrap_or("");
                if known.iter().any(|n| n == to) { Ok(a.clone()) } else { Err(format!("there is no specialist called {to}; the specialists are {}", known.join(", "))) }
            })]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_an_extension_named_microagent_with_its_one_tool() {
        let exts: Vec<Box<dyn Extension>> = vec![
            Box::new(Memory::new(vec!["likes tea".into()])),
            Box::new(Skills::new(vec![Skill::new("crisp-writing", "Use when writing.", "Short sentences.")])),
            Box::new(Specialists { list: vec![Specialist::new("writer", "Writes")] }),
        ];
        let tools: Vec<String> = exts.iter().flat_map(|e| e.tools()).map(|t| t.name).collect();
        assert_eq!(tools, [REMEMBER, USE_SKILL, DELEGATE]);
        assert!(exts.iter().all(|e| e.info().name == KERNEL));
        assert!(Skills::default().tools().is_empty() && Specialists::default().tools().is_empty() && Memory::default().tools().is_empty());
    }

    #[test]
    fn their_state_goes_through_save_and_load() {
        let mut m = Memory::new(vec!["a".into()]);
        m.keep("b".into());
        let mut back = Memory::default();
        back.load("0.6.0", &m.save()).unwrap();
        assert_eq!((back.notes, back.new_notes, back.on), (vec!["a".to_owned(), "b".to_owned()], vec!["b".to_owned()], true));
        let mut s = Skills::new(vec![Skill::new("crisp-writing", "Use when writing.", "Short sentences.")]);
        assert!(s.read("crisp-writing", true).1);
        let mut back = Skills::default();
        back.load("0.6.0", &s.save()).unwrap();
        assert_eq!(back.loaded, ["crisp-writing"]);
    }
}
