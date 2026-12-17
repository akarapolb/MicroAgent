//! From the facts a driver gives about an app's window to what a call would do.

use microagent::{Effect, Judgement, Proposed, Sends};
use serde_json::Value;

use crate::app_place;
use crate::fields;
use crate::words::{says, Says};

/// A text fact, trimmed; empty when missing.
pub(crate) fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().map(str::trim).unwrap_or("")
}

/// The window a call is made in, as the facts give it.
pub(crate) struct Win<'a> {
    /// The app: the place of the call.
    pub app: String,
    pub facts: &'a Value,
}

impl Win<'_> {
    pub fn judgement(&self, title: &str, effects: &[Effect]) -> Judgement {
        let j = Judgement::new(title, &self.app, effects);
        let w = text(self.facts, "window");
        if w.is_empty() { j } else { j.fact("Window", w) }
    }
}

/// Programs a double-click or Enter would start: nobody can say what they do.
const RUNS: &[&str] = &["exe", "bat", "cmd", "com", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "msp", "scr", "pif", "lnk", "hta", "cpl", "reg", "jar", "appref-ms", "application"];

/// Whether a control is a file that would run as a program.
pub(crate) fn runs(c: &Value) -> bool {
    let path = [text(c, "path"), text(c, "name")].into_iter().find(|p| !p.is_empty()).unwrap_or("");
    path.rsplit_once('.').is_some_and(|(_, ext)| RUNS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The driver's own reasons to be careful about a control, as sentences.
fn reasons(c: &Value) -> Vec<&str> {
    c["risk"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// What the words say, as effects and what is sent.
pub(crate) fn effects_of(said: Option<Says>) -> (Effect, Sends) {
    match said {
        Some(Says::Buy) => (Effect::Buy, Sends::NotKnown),
        Some(Says::Sign) => (Effect::Sign, Sends::NotKnown),
        Some(Says::Send) => (Effect::Send, Sends::NotKnown),
        Some(Says::Delete) | Some(Says::DontSave) => (Effect::Delete, Sends::Nothing),
        Some(Says::Replace) => (Effect::Change, Sends::Nothing),
        Some(Says::Save) => (Effect::Change, Sends::Nothing),
        Some(Says::SaveAs) | Some(Says::Yes) | Some(Says::No) | None => (Effect::Act, Sends::Nothing),
    }
}

pub(crate) fn judge(call: &Proposed, facts: &Value, last_app: &str) -> Judgement {
    let a = &call.args;
    let mut app = app_place(a, facts);
    if app.is_empty() && call.tool != "computer_apps" {
        app = last_app.to_owned();
    }
    let w = Win { app, facts };
    let j = judge_in(call, &w);
    // What the model said is there can make a call stricter, never milder: it is not the app's word.
    let label = text(a, "label");
    match effects_of(says(label)) {
        (e, sends) if label_matters(e) && !j.effects.contains(&e) && !j.effects.contains(&Effect::Secret) => {
            let mut j = j.fact("The model says", label);
            j.effects.push(e);
            if j.sends == Sends::Nothing {
                j.sends = sends;
            }
            j
        }
        _ if !label.is_empty() && j.effects.contains(&Effect::Unclear) => j.fact("The model says", label),
        _ => j,
    }
}

fn label_matters(e: Effect) -> bool {
    matches!(e, Effect::Send | Effect::Buy | Effect::Sign | Effect::Delete | Effect::Overwrite)
}

fn judge_in(call: &Proposed, w: &Win) -> Judgement {
    let a = &call.args;
    let facts = w.facts;
    let app = w.app.as_str();
    let control = facts.get("control").filter(|c| c.is_object());
    match call.tool.as_str() {
        "computer_apps" => Judgement::new("List the open apps", "", &[Effect::Look]),
        "computer_screenshot" => w.judgement(&format!("Take a picture of {app}"), &[Effect::Look]),
        "computer_scroll" => w.judgement(&format!("Scroll {} in {app}", text(a, "direction")), &[Effect::Look]),
        "computer_wait" => Judgement::new("Wait", &w.app, &[Effect::Look]),
        "computer_open_app" => Judgement::new(&format!("Open {app}"), app, &[Effect::Act]).fact("App", app),
        "computer_click_control" => match control {
            Some(c) => click(c, "Click", w),
            // The app has no control by that name now: nothing to show the person.
            None => w.judgement(&format!("Click \"{}\"", text(a, "control")), &[Effect::Unclear]).fact("Control", text(a, "control")),
        },
        "computer_click" | "computer_double_click" | "computer_right_click" | "computer_move" => {
            let verb = match call.tool.as_str() {
                "computer_click" => "Click",
                "computer_double_click" => "Double-click",
                "computer_right_click" => "Right-click",
                _ => "Move to",
            };
            let at = format!("{}, {}", a["x"], a["y"]);
            match control {
                Some(c) => click(c, verb, w).fact("Point", &at),
                // A bare point: the app names nothing there, so nobody can say what a click does.
                None if verb == "Move to" => w.judgement(&format!("Move the pointer to {at}"), &[Effect::Act]).fact("Point", &at),
                None => w.judgement(&format!("{verb} at {at}"), &[Effect::Unclear]).fact("Point", &at),
            }
        }
        "computer_type" => type_in(control, text(a, "text"), w),
        "computer_key" => key(control, text(a, "key"), w),
        "computer_steps" => steps(a, w),
        other => w.judgement(other, &[Effect::Unclear]),
    }
}

/// A click on a control the app names.
pub(crate) fn click(c: &Value, verb: &str, w: &Win) -> Judgement {
    let name = text(c, "name");
    let role = match text(c, "role") {
        "" => "control",
        r => r,
    };
    let title = format!("{verb} {role} \"{name}\"");
    if name.is_empty() && text(c, "automationId").is_empty() {
        // The app gives it no name: nothing to show the person.
        return w.judgement(&title, &[Effect::Unclear]).fact("Control", role);
    }
    let shown = if name.is_empty() { text(c, "automationId") } else { name };
    let with = |j: Judgement| {
        let mut j = j.fact("Control", shown).fact("Role", role);
        for k in ["path", "value"] {
            let v = text(c, k);
            if !v.is_empty() {
                j = j.fact(if k == "path" { "File" } else { "Value" }, v);
            }
        }
        let why = reasons(c);
        if !why.is_empty() {
            j = j.fact("Why", &why.join("; "));
        }
        j
    };
    // A right-click opens a menu, and a move only points: the menu's item decides.
    if verb == "Right-click" || verb == "Move to" {
        return with(w.judgement(&title, &[Effect::Act]));
    }
    if c.get("enabled") == Some(&Value::Bool(false)) {
        return with(w.judgement(&title, &[Effect::Act])).fact("Enabled", "no");
    }
    if fields::sign_in(c, w.facts) {
        // Signing in sends what the person typed: they do it themselves.
        return w.judgement(&title, &[Effect::Secret]).fact("Button", shown).fact("Kind", "sign-in").secret(&[shown]);
    }
    if (verb == "Double-click" || matches!(role, "listitem" | "dataitem" | "treeitem")) && runs(c) {
        return with(w.judgement(&title, &[Effect::Unclear])).fact("Runs", "a program");
    }
    if role == "hyperlink" {
        let to = text(c, "value");
        return with(w.judgement(&title, &[Effect::Send])).sends(if to.is_empty() { Sends::NotKnown } else { Sends::Text(to.to_owned()) });
    }
    if !reasons(c).is_empty() {
        return with(w.judgement(&title, &[Effect::Send])).sends(Sends::NotKnown);
    }
    let (effect, sends) = effects_of(says(name));
    with(w.judgement(&title, &[effect])).sends(sends)
}

/// Typing where the app has the keyboard.
fn type_in(control: Option<&Value>, typed: &str, w: &Win) -> Judgement {
    match control {
        Some(c) => {
            let name = text(c, "name");
            let shown = if name.is_empty() { text(c, "role") } else { name };
            if let Some(kind) = fields::secret(c, w.facts) {
                // What would be typed is not shown either: it may be the secret itself.
                return w.judgement(&format!("Fill in \"{shown}\""), &[Effect::Secret]).fact("Field", shown).fact("Kind", kind).secret(&[shown]);
            }
            w.judgement(&format!("Type into \"{shown}\""), &[Effect::Act]).fact("Box", shown).fact("Text", typed).sends(Sends::Text(typed.to_owned()))
        }
        // Nobody can say where the keys go.
        None => w.judgement("Type where the keyboard is", &[Effect::Unclear]).fact("Text", typed).sends(Sends::Text(typed.to_owned())),
    }
}

/// Keys that only move around: within a box, a list or a sheet.
pub(crate) const MOVES: &[&str] = &["tab", "shift+tab", "up", "down", "left", "right", "home", "end", "pageup", "pagedown", "ctrl+home", "ctrl+end", "escape", "shift+up", "shift+down", "shift+left", "shift+right", "ctrl+a", "ctrl+c"];

/// Pressing a key where the app has the keyboard.
fn key(control: Option<&Value>, k: &str, w: &Win) -> Judgement {
    let title = format!("Press {k}");
    // A letter, or pasting, in a box only the person fills in types the secret.
    if let Some(c) = control {
        let types = k.chars().count() == 1 || k.strip_prefix("shift+").is_some_and(|l| l.chars().count() == 1) || matches!(k, "ctrl+v" | "shift+insert" | "space");
        if let Some(kind) = fields::secret(c, w.facts).filter(|_| types) {
            let shown = match text(c, "name") {
                "" => text(c, "role"),
                n => n,
            };
            return w.judgement(&format!("Fill in \"{shown}\""), &[Effect::Secret]).fact("Field", shown).fact("Kind", kind).secret(&[shown]);
        }
    }
    let at = |j: Judgement| match control {
        Some(c) => j.fact("Control", text(c, "name")),
        None => j,
    };
    let effect = if MOVES.contains(&k) || k.chars().count() == 1 || k.strip_prefix("shift+").is_some_and(|l| l.chars().count() == 1) {
        Effect::Act
    } else {
        Effect::Unclear
    };
    at(w.judgement(&title, &[effect]).fact("Key", k))
}

/// Several steps in one call: each judged as if alone, all shown together.
fn steps(a: &Value, w: &Win) -> Judgement {
    let list: Vec<&Value> = a["steps"].as_array().into_iter().flatten().collect();
    let given: Vec<&Value> = w.facts["steps"].as_array().into_iter().flatten().collect();
    let mut parts = Vec::new();
    for (i, s) in list.iter().enumerate() {
        let f = given.get(i).copied().unwrap_or(&Value::Null);
        let control = f.get("control").filter(|c| c.is_object());
        let part = match s["do"].as_str().unwrap_or("") {
            "click_control" => match control {
                Some(c) => click(c, "Click", w),
                None => Judgement::new(&format!("Click \"{}\"", text(s, "control")), &w.app, &[Effect::Unclear]).fact("Control", text(s, "control")),
            },
            "type" => type_in(control, text(s, "text"), w),
            "key" => key(control, text(s, "key"), w),
            _ => Judgement::new(&format!("Wait {} s", s["seconds"]), &w.app, &[Effect::Look]),
        };
        parts.push(part);
    }
    merge(&format!("Do {} steps in {}", parts.len(), w.app), w, parts)
}

/// One judgement for several steps: every effect, every fact numbered by its step, and all the
/// text they send.
pub(crate) fn merge(title: &str, w: &Win, parts: Vec<Judgement>) -> Judgement {
    let mut effects: Vec<Effect> = Vec::new();
    let mut j = w.judgement(title, &[]);
    let mut sent = Vec::new();
    let mut unknown = false;
    let mut secret = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        for e in &p.effects {
            if !effects.contains(e) {
                effects.push(*e);
            }
        }
        j = j.fact(&format!("Step {}", i + 1), &p.title);
        for f in p.facts.iter().filter(|f| f.name != "Window") {
            j = j.fact(&format!("{}. {}", i + 1, f.name), &f.value);
        }
        match &p.sends {
            Sends::Text(t) => sent.push(t.clone()),
            Sends::NotKnown => unknown = true,
            Sends::Nothing => {}
        }
        secret.extend(p.secret.iter().cloned());
    }
    if effects.is_empty() {
        effects.push(Effect::Unclear);
    }
    j.effects = effects;
    j.secret = secret;
    j.sends = if unknown {
        Sends::NotKnown
    } else if sent.is_empty() {
        Sends::Nothing
    } else {
        Sends::Text(sent.join("\n"))
    };
    j
}
