//! Plugins: tools described by a manifest, carried out by the host, judged by the kernel.
//!
//! A plugin cannot loosen anything. Its name always starts with `plugin:`, so it cannot pass for
//! the browser or take another extension's permissions. The host sets a [`Ceiling`]: the effects
//! its tools may have at all. The person agrees to a manifest when it is installed, and again
//! when an update asks for more ([`Manifest::review`]). Every argument to a plugin counts as sent,
//! whatever the plugin says, and its results count as outside and private text.
//!
//! ```
//! use microagent::{Ceiling, Effect, Manifest, Plugin};
//! let text = r#"{
//!   "name": "invoices", "version": "1.0.0", "description": "Find invoices in the ledger.",
//!   "tools": [{ "name": "find", "description": "Find an invoice by number", "effects": ["look"],
//!               "args": [{ "name": "number", "kind": "text", "description": "The invoice number" }] }]
//! }"#;
//! let manifest = Manifest::parse(text).unwrap();
//! assert!(manifest.review(None).needs_yes(), "the person agrees at install");
//! let plugin = Plugin::new(manifest.clone(), &manifest, Ceiling::new(&[Effect::Look])).unwrap();
//! assert_eq!(plugin.name(), "plugin:invoices");
//! ```

use std::fmt;

use serde_json::{Map, Value};

use crate::extension::{Context, Extension, Info, Proposed};
use crate::gate::{Effect, Judged, Judgement, Level, Marks, Sends, Verdict};
use crate::skill::Skill;
use crate::tool::{Arg, Kind, Risk, Tool, ToolCall, ToolOutput};

/// Every plugin's extension name starts with this.
pub const PLUGIN_PREFIX: &str = "plugin:";

/// The longest plugin name.
pub const MAX_PLUGIN_NAME: usize = 40;

/// What a plugin says about itself. Read with [`Manifest::parse`]; anything it does not know or
/// cannot check is an error, never a guess.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Manifest {
    /// Lowercase letters, digits and single hyphens.
    pub name: String,
    pub version: String,
    pub description: String,
    pub tools: Vec<PluginTool>,
    pub skills: Vec<Skill>,
    /// What it needs from the host, in words the person reads at install: `network: api.example.com`.
    pub needs: Vec<String>,
}

/// One tool of a plugin.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PluginTool {
    /// Its name in the manifest. The model sees it as `<plugin>__<name>`.
    pub name: String,
    pub description: String,
    pub args: Vec<PluginArg>,
    /// What a call does, as the plugin says. The kernel never takes it as milder than the effect.
    pub effects: Vec<Effect>,
    /// Where it acts. Permissions for the task are kept per place. By default the plugin itself.
    pub place: String,
    /// Its name where it runs, when that differs: an MCP server's own name for the tool, which may
    /// hold characters the model's tool names cannot. By default `name`.
    pub remote: String,
    /// What it says about itself that the kernel does not trust, shown to the person at review:
    /// an MCP server's "read-only" hint. It never makes a call milder than its effects.
    pub said: Vec<String>,
}

/// One argument of a plugin's tool.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PluginArg {
    pub name: String,
    pub kind: Kind,
    pub required: bool,
    pub description: String,
}

/// Why a manifest cannot be read: where, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError {
    /// The part of the manifest: `tools[0].effects`.
    pub at: String,
    pub why: String,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.at.is_empty() {
            write!(f, "the manifest {}", self.why)
        } else {
            write!(f, "the manifest's {} {}", self.at, self.why)
        }
    }
}

impl std::error::Error for ManifestError {}

fn bad(at: &str, why: &str) -> ManifestError {
    ManifestError { at: at.to_owned(), why: why.to_owned() }
}

fn text(obj: &Map<String, Value>, key: &str, at: &str, required: bool) -> Result<String, ManifestError> {
    match obj.get(key) {
        None | Some(Value::Null) if !required => Ok(String::new()),
        None | Some(Value::Null) => Err(bad(&join(at, key), "is missing")),
        Some(Value::String(s)) if required && s.trim().is_empty() => Err(bad(&join(at, key), "is empty")),
        Some(Value::String(s)) => Ok(s.trim().to_owned()),
        Some(_) => Err(bad(&join(at, key), "must be text")),
    }
}

fn list<'a>(obj: &'a Map<String, Value>, key: &str, at: &str) -> Result<&'a [Value], ManifestError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(_) => Err(bad(&join(at, key), "must be a list")),
    }
}

fn object<'a>(v: &'a Value, at: &str) -> Result<&'a Map<String, Value>, ManifestError> {
    v.as_object().ok_or_else(|| bad(at, "must be an object"))
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_owned()
    } else {
        format!("{at}.{key}")
    }
}

/// Lowercase letters, digits and single hyphens, not at either end.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// Letters, digits, `_` and `-`, with no `__`, which joins the plugin's name to the tool's.
fn tool_name_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && !name.contains("__")
}

fn kind_of(name: &str) -> Option<Kind> {
    Some(match name.trim().to_lowercase().as_str() {
        "text" | "string" => Kind::Text,
        "number" | "integer" => Kind::Number,
        "bool" | "boolean" => Kind::Bool,
        "list" | "array" => Kind::List,
        "object" => Kind::Object,
        "any" => Kind::Any,
        _ => return None,
    })
}

const EFFECTS: [Effect; 10] = [Effect::Look, Effect::Act, Effect::Make, Effect::Change, Effect::Send, Effect::Buy, Effect::Delete, Effect::Overwrite, Effect::Sign, Effect::Secret];

fn effect_of(name: &str) -> Option<Effect> {
    let e = Effect::from_name(name);
    (e != Effect::Unclear || name.trim().eq_ignore_ascii_case("unclear")).then_some(e)
}

impl Manifest {
    /// Reads a manifest from JSON. A broken one gives an error that names the part and what is
    /// wrong with it: a missing name, a tool with no effects, an effect it does not know.
    pub fn parse(text: &str) -> Result<Manifest, ManifestError> {
        let v: Value = serde_json::from_str(text).map_err(|e| bad("", &format!("is not JSON: {e}")))?;
        Manifest::from_json(&v)
    }

    /// Reads a manifest from JSON already parsed.
    pub fn from_json(v: &Value) -> Result<Manifest, ManifestError> {
        let obj = object(v, "")?;
        let name = self::text(obj, "name", "", true)?;
        if !plain_name(&name) || name.len() > MAX_PLUGIN_NAME {
            return Err(bad("name", &format!("must be lowercase letters, digits and single hyphens, at most {MAX_PLUGIN_NAME} characters: {name:?}")));
        }
        let version = self::text(obj, "version", "", true)?;
        let description = self::text(obj, "description", "", true)?;
        let mut tools: Vec<PluginTool> = Vec::new();
        for (i, t) in list(obj, "tools", "")?.iter().enumerate() {
            let at = format!("tools[{i}]");
            let tool = PluginTool::from_json(t, &at, &name)?;
            if tools.iter().any(|o| o.name == tool.name) {
                return Err(bad(&join(&at, "name"), &format!("is used twice: {}", tool.name)));
            }
            tools.push(tool);
        }
        let mut skills: Vec<Skill> = Vec::new();
        for (i, s) in list(obj, "skills", "")?.iter().enumerate() {
            let at = format!("skills[{i}]");
            let o = object(s, &at)?;
            let skill = Skill::new(&self::text(o, "name", &at, true)?, &self::text(o, "description", &at, true)?, &self::text(o, "body", &at, true)?);
            skill.check().map_err(|why| bad(&at, &why))?;
            if skills.iter().any(|k| k.name == skill.name) {
                return Err(bad(&join(&at, "name"), &format!("is used twice: {}", skill.name)));
            }
            skills.push(skill);
        }
        if tools.is_empty() && skills.is_empty() {
            return Err(bad("", "has no tools and no skills"));
        }
        let mut needs = Vec::new();
        for (i, n) in list(obj, "needs", "")?.iter().enumerate() {
            match n.as_str().map(str::trim) {
                Some(s) if !s.is_empty() => needs.push(s.to_owned()),
                _ => return Err(bad(&format!("needs[{i}]"), "must be text that is not empty")),
            }
        }
        Ok(Manifest { name, version, description, tools, skills, needs })
    }

    /// The manifest as JSON, in the form [`Manifest::parse`] reads, for the host to store what
    /// the person agreed to.
    pub fn to_json(&self) -> Value {
        let tools: Vec<Value> = self
            .tools
            .iter()
            .map(|t| {
                let args: Vec<Value> = t.args.iter().map(|a| serde_json::json!({"name": a.name, "kind": kind_name(a.kind), "required": a.required, "description": a.description})).collect();
                let effects: Vec<&str> = t.effects.iter().map(|e| e.name()).collect();
                serde_json::json!({"name": t.name, "description": t.description, "effects": effects, "place": t.place, "remote": t.remote, "said": t.said, "args": args})
            })
            .collect();
        let skills: Vec<Value> = self.skills.iter().map(|s| serde_json::json!({"name": s.name, "description": s.description, "body": s.body})).collect();
        serde_json::json!({"name": self.name, "version": self.version, "description": self.description, "tools": tools, "skills": skills, "needs": self.needs})
    }

    /// The text a publisher signs, and the host checks a signature against: the manifest as
    /// JSON with its keys in order and no spaces, so the same manifest always gives the same text.
    pub fn signed_text(&self) -> String {
        let mut out = String::new();
        canonical(&self.to_json(), &mut out);
        out
    }

    /// Its extension name: `plugin:<name>`.
    pub fn extension_name(&self) -> String {
        format!("{PLUGIN_PREFIX}{}", self.name)
    }

    /// What the person is shown before installing it, or before an update: compared with the
    /// manifest they agreed to before (`None` at the first install).
    pub fn review(&self, agreed: Option<&Manifest>) -> Review {
        let Some(old) = agreed else {
            let mut more: Vec<String> = Vec::new();
            for t in &self.tools {
                more.push(format!("tool {}: {} ({}), at {}{}", t.name, t.description, effect_list(&t.effects), t.place, said(&t.said)));
            }
            for s in &self.skills {
                more.push(format!("skill {}: {}", s.name, s.description));
            }
            for n in &self.needs {
                more.push(format!("needs {n}"));
            }
            return Review { first: true, more, other: Vec::new() };
        };
        let mut more = Vec::new();
        let mut other = Vec::new();
        if old.name != self.name {
            more.push(format!("a different plugin: {} instead of {}", self.name, old.name));
        }
        if old.version != self.version {
            other.push(format!("version {} instead of {}", self.version, old.version));
        }
        if old.description != self.description {
            other.push(format!("description: {}", self.description));
        }
        for t in &self.tools {
            match old.tools.iter().find(|o| o.name == t.name) {
                None => more.push(format!("new tool {}: {} ({}), at {}{}", t.name, t.description, effect_list(&t.effects), t.place, said(&t.said))),
                Some(o) => {
                    let added: Vec<Effect> = t.effects.iter().copied().filter(|e| !o.effects.contains(e)).collect();
                    if !added.is_empty() {
                        more.push(format!("tool {} may now also {}", t.name, effect_list(&added)));
                    }
                    if o.place != t.place {
                        more.push(format!("tool {} now acts at {} instead of {}", t.name, t.place, o.place));
                    }
                    if o.remote != t.remote {
                        more.push(format!("tool {} now runs {} instead of {}", t.name, t.remote, o.remote));
                    }
                    let new_args: Vec<&str> = t.args.iter().filter(|a| !o.args.iter().any(|b| b.name == a.name)).map(|a| a.name.as_str()).collect();
                    if !new_args.is_empty() {
                        more.push(format!("tool {} now takes {}", t.name, new_args.join(", ")));
                    }
                    if o.description != t.description {
                        other.push(format!("tool {}: {}", t.name, t.description));
                    }
                    if o.said != t.said {
                        other.push(format!("tool {} now{}", t.name, if t.said.is_empty() { " says nothing about itself".to_owned() } else { said(&t.said) }));
                    }
                    let fewer: Vec<Effect> = o.effects.iter().copied().filter(|e| !t.effects.contains(e)).collect();
                    if !fewer.is_empty() {
                        other.push(format!("tool {} no longer may {}", t.name, effect_list(&fewer)));
                    }
                }
            }
        }
        for o in &old.tools {
            if !self.tools.iter().any(|t| t.name == o.name) {
                other.push(format!("tool {} is gone", o.name));
            }
        }
        for s in &self.skills {
            match old.skills.iter().find(|o| o.name == s.name) {
                None => more.push(format!("new skill {}: {}", s.name, s.description)),
                Some(o) if o != s => more.push(format!("skill {} has new instructions", s.name)),
                Some(_) => {}
            }
        }
        for n in &self.needs {
            if !old.needs.contains(n) {
                more.push(format!("needs {n}"));
            }
        }
        Review { first: false, more, other }
    }
}

fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                canonical(&o[*k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Text => "text",
        Kind::Number => "number",
        Kind::Bool => "bool",
        Kind::List => "list",
        Kind::Object => "object",
        Kind::Any => "any",
    }
}

/// What a tool says about itself, after its line at review: shown, not trusted.
fn said(said: &[String]) -> String {
    if said.is_empty() {
        String::new()
    } else {
        format!("; {} (not checked)", said.join("; "))
    }
}

fn effect_list(effects: &[Effect]) -> String {
    effects.iter().map(|e| e.name()).collect::<Vec<_>>().join(", ")
}

impl PluginTool {
    fn from_json(v: &Value, at: &str, plugin: &str) -> Result<PluginTool, ManifestError> {
        let obj = object(v, at)?;
        let name = text(obj, "name", at, true)?;
        let full = format!("{plugin}__{name}");
        if !tool_name_ok(&name) || full.len() > 64 {
            return Err(bad(&join(at, "name"), &format!("must be letters, digits, _ and -, with no __, and with the plugin's name at most 64 characters: {name:?}")));
        }
        let description = text(obj, "description", at, true)?;
        let mut effects = Vec::new();
        for (i, e) in list(obj, "effects", at)?.iter().enumerate() {
            let s = e.as_str().ok_or_else(|| bad(&format!("{at}.effects[{i}]"), "must be text"))?;
            let effect = effect_of(s).ok_or_else(|| {
                let known: Vec<&str> = EFFECTS.iter().map(|e| e.name()).collect();
                bad(&format!("{at}.effects[{i}]"), &format!("is not an effect this version knows: {s:?}. Known: {}, unclear", known.join(", ")))
            })?;
            if !effects.contains(&effect) {
                effects.push(effect);
            }
        }
        if effects.is_empty() {
            return Err(bad(&join(at, "effects"), "is missing or empty: say what the tool does, such as [\"look\"]"));
        }
        let place = match text(obj, "place", at, false)? {
            p if p.is_empty() => format!("{PLUGIN_PREFIX}{plugin}"),
            p => p,
        };
        let remote = match text(obj, "remote", at, false)? {
            r if r.is_empty() => name.clone(),
            r => r,
        };
        let mut said = Vec::new();
        for (i, n) in list(obj, "said", at)?.iter().enumerate() {
            match n.as_str().map(str::trim) {
                Some(s) if !s.is_empty() => said.push(s.to_owned()),
                _ => return Err(bad(&format!("{at}.said[{i}]"), "must be text that is not empty")),
            }
        }
        let mut args: Vec<PluginArg> = Vec::new();
        for (i, a) in list(obj, "args", at)?.iter().enumerate() {
            let aat = format!("{at}.args[{i}]");
            let o = object(a, &aat)?;
            let name = text(o, "name", &aat, true)?;
            let kind_text = text(o, "kind", &aat, false)?;
            let kind = if kind_text.is_empty() { Kind::Text } else { kind_of(&kind_text).ok_or_else(|| bad(&join(&aat, "kind"), &format!("is not a kind this version knows: {kind_text:?}. Known: text, number, bool, list, object, any")))? };
            let required = match o.get("required") {
                None | Some(Value::Null) => true,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(bad(&join(&aat, "required"), "must be true or false")),
            };
            if args.iter().any(|x| x.name == name) {
                return Err(bad(&join(&aat, "name"), &format!("is used twice: {name}")));
            }
            args.push(PluginArg { name, kind, required, description: text(o, "description", &aat, false)? });
        }
        Ok(PluginTool { name, description, args, effects, place, remote, said })
    }
}

/// What changed, for the person to read before they agree.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Review {
    /// The first install: everything is new.
    pub first: bool,
    /// What it may do now that it could not before: new tools, effects, places, arguments,
    /// skills and needs. Any of these needs the person's yes.
    pub more: Vec<String>,
    /// Other changes, shown but needing no new yes: a new version, new words, less than before.
    pub other: Vec<String>,
}

impl Review {
    /// Whether the person must agree before it is used.
    pub fn needs_yes(&self) -> bool {
        self.first || !self.more.is_empty()
    }
}

/// The effects the host lets a plugin have at all. A tool with any other effect is not installed,
/// and a call with one is refused. A plugin cannot raise it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ceiling {
    effects: Vec<Effect>,
}

impl Ceiling {
    pub fn new(effects: &[Effect]) -> Ceiling {
        Ceiling { effects: effects.to_vec() }
    }

    /// Looking only: for a plugin the host knows nothing about.
    pub fn lowest() -> Ceiling {
        Ceiling::new(&[Effect::Look])
    }

    pub fn allows(&self, effect: Effect) -> bool {
        self.effects.contains(&effect)
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }
}

/// What the host found when it checked a plugin's signature. The library checks no signature and
/// holds no keys: the host does, with whatever scheme it trusts, and passes the result in. A
/// manifest that says it is signed or trusted is not believed; only this counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trust {
    /// No signature, or the host did not check one.
    Unknown,
    /// The host checked a signature by `by` over exactly `text`, which must be the manifest's
    /// [`Manifest::signed_text`]: a manifest changed after it was signed is not covered.
    Signed { by: String, text: String },
    /// There was a signature, and it did not hold. Why, for the person.
    Failed(String),
}

/// The publishers this app trusts, each with the ceiling the host gives its plugins. Set by the
/// host, never by a plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Publishers {
    known: Vec<(String, Ceiling)>,
}

/// A plugin's standing in this app: the ceiling to install it under, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Trusted {
    pub ceiling: Ceiling,
    /// The publisher, when a signature by one this app trusts covers the manifest.
    pub by: Option<String>,
    /// Why, in one sentence for the person.
    pub why: String,
}

impl Publishers {
    pub fn new() -> Publishers {
        Publishers::default()
    }

    /// Trusts plugins signed by `by` up to `ceiling`.
    pub fn trust(mut self, by: &str, ceiling: Ceiling) -> Publishers {
        self.known.retain(|(b, _)| b != by);
        self.known.push((by.to_owned(), ceiling));
        self
    }

    /// The ceiling for this manifest, given what the host found about its signature. Anything
    /// short of a signature by a known publisher over this very manifest gets [`Ceiling::lowest`].
    pub fn ceiling(&self, manifest: &Manifest, trust: &Trust) -> Trusted {
        let lowest = |why: String| Trusted { ceiling: Ceiling::lowest(), by: None, why };
        match trust {
            Trust::Unknown => lowest(format!("The plugin {} is not signed by anyone this app knows, so it may only look.", manifest.name)),
            Trust::Failed(why) => lowest(format!("The signature of the plugin {} did not hold ({why}), so it may only look.", manifest.name)),
            Trust::Signed { by, text } => match self.known.iter().find(|(b, _)| b == by) {
                None => lowest(format!("The plugin {} is signed by {by}, whom this app does not know, so it may only look.", manifest.name)),
                Some(_) if *text != manifest.signed_text() => lowest(format!("The plugin {} was changed after {by} signed it, so it may only look.", manifest.name)),
                Some((_, ceiling)) => Trusted { ceiling: ceiling.clone(), by: Some(by.clone()), why: format!("The plugin {} is signed by {by}.", manifest.name) },
            },
        }
    }
}

/// Why a plugin cannot be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// It asks for more than the person agreed to. The host shows [`Manifest::review`] and asks.
    NeedsYes(Vec<String>),
    /// A tool's effect is above the host's ceiling.
    AboveCeiling { tool: String, effect: Effect },
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::NeedsYes(more) => write!(f, "the plugin asks for more than the person agreed to: {}", more.join("; ")),
            PluginError::AboveCeiling { tool, effect } => write!(f, "the tool {tool} may {}, which this app does not allow plugins to do", effect.name()),
        }
    }
}

impl std::error::Error for PluginError {}

/// A plugin as an [`Extension`]. The host carries out its calls, as for any tool; the kernel
/// judges them from the manifest, under the host's ceiling.
pub struct Plugin {
    manifest: Manifest,
    ceiling: Ceiling,
}

impl Plugin {
    /// Installs a plugin the person agreed to. `agreed` is the manifest they said yes to, as the
    /// host stored it; it fails if `manifest` asks for more, or has an effect above `ceiling`.
    pub fn new(manifest: Manifest, agreed: &Manifest, ceiling: Ceiling) -> Result<Plugin, PluginError> {
        let review = manifest.review(Some(agreed));
        if !review.more.is_empty() {
            return Err(PluginError::NeedsYes(review.more));
        }
        for t in &manifest.tools {
            if let Some(e) = t.effects.iter().find(|e| !ceiling.allows(**e)) {
                return Err(PluginError::AboveCeiling { tool: t.name.clone(), effect: *e });
            }
        }
        Ok(Plugin { manifest, ceiling })
    }

    /// `plugin:<name>`.
    pub fn name(&self) -> String {
        self.manifest.extension_name()
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Its skills, for [`crate::Agent::with_skills`].
    pub fn skills(&self) -> Vec<Skill> {
        self.manifest.skills.clone()
    }

    /// The tool's name in the manifest, from the name the model calls: `invoices__find` is `find`.
    pub fn tool_of<'a>(&self, called: &'a str) -> Option<&'a str> {
        called.strip_prefix(&self.manifest.name)?.strip_prefix("__")
    }

    /// The tool's name where it runs, from the name the model calls: what the host passes to an
    /// MCP server's `tools/call`. `None` for a tool the person did not agree to.
    pub fn remote_of(&self, called: &str) -> Option<&str> {
        self.tool(called).map(|t| t.remote.as_str())
    }

    /// The tool the model calls by this name, as the person agreed to it.
    pub fn tool(&self, called: &str) -> Option<&PluginTool> {
        let name = self.tool_of(called)?;
        self.manifest.tools.iter().find(|t| t.name == name)
    }
}

impl Extension for Plugin {
    fn info(&self) -> Info {
        Info::new(&self.name(), &self.manifest.version)
    }

    fn tools(&self) -> Vec<Tool> {
        self.manifest
            .tools
            .iter()
            .map(|t| {
                let mut tool = Tool::new(&format!("{}__{}", self.manifest.name, t.name), &t.description).risk(Risk::Outside);
                tool.args = t.args.iter().map(|a| Arg { name: a.name.clone(), kind: a.kind, required: a.required, help: a.description.clone() }).collect();
                tool
            })
            .collect()
    }

    /// From the manifest: its effects and place. What the call carries is every argument, shown
    /// to the person as facts.
    fn judge(&self, call: &Proposed, _facts: &Value, _ctx: &Context) -> Judgement {
        let Some(t) = self.tool(&call.tool) else {
            return Judgement::unclear();
        };
        let mut j = Judgement::new(&format!("Use {} from the plugin {}", t.name, self.manifest.name), &t.place, &t.effects);
        if let Some(args) = call.args.as_object() {
            for (k, v) in args {
                let shown = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                j = j.fact(k, &shown);
            }
        }
        j.sends(Sends::Text(call.args.to_string()))
    }

    /// Its answer counts as outside and private, whatever the host or the plugin marked it.
    fn absorb(&mut self, _call: &ToolCall, out: ToolOutput) -> ToolOutput {
        out.marked(Marks::both())
    }

    /// Its own calls stay under the ceiling, whatever they were judged to do.
    fn guard(&self, call: &Judged, _args: &Value, _ctx: &Context) -> Verdict {
        if call.extension != self.name() {
            return Verdict::free();
        }
        match call.judgement.effects.iter().find(|e| !self.ceiling.allows(**e)) {
            Some(e) => Verdict::new(Level::Refuse, &format!("this app does not allow the plugin {} to {}", self.manifest.name, e.name())),
            None => Verdict::free(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::Seen;

    #[test]
    fn its_own_calls_stay_under_the_ceiling() {
        let m = Manifest::parse(r#"{"name":"ledger","version":"1","description":"d","tools":[{"name":"find","description":"x","effects":["look"]}]}"#).unwrap();
        let p = Plugin::new(m.clone(), &m, Ceiling::lowest()).unwrap();
        let (marks, seen) = (Marks::none(), Seen::default());
        let ctx = Context { agent: crate::types::AgentId(0), marks: &marks, seen: &seen, handed: &[] };
        let judged = |ext: &str, effects: &[Effect]| Judged { extension: ext.into(), tool: "ledger__find".into(), judgement: Judgement::new("t", "p", effects), inspected: Value::Null, verdict: Verdict::free() };
        assert_eq!(p.guard(&judged("plugin:ledger", &[Effect::Look]), &Value::Null, &ctx).level, Level::Free);
        assert_eq!(p.guard(&judged("plugin:ledger", &[Effect::Buy]), &Value::Null, &ctx).level, Level::Refuse);
        assert_eq!(p.guard(&judged("browser", &[Effect::Buy]), &Value::Null, &ctx).level, Level::Free, "it guards only its own calls");
    }
}
