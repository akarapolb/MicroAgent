//! From the facts a driver gives about an app's window to what a call would do.

use microagent::{Effect, Judgement, Proposed, Sends};
use serde_json::Value;

use crate::{apps, fields};
use crate::words::{says, Says, DELETE, SAVE, SEND};
use crate::{app_place, Confirm};
use microagent_browser::has_word;

/// A text fact, trimmed; empty when missing.
pub(crate) fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().map(str::trim).unwrap_or("")
}

/// The window a call is made in, as the facts give it.
pub(crate) struct Win<'a> {
    /// The app: the place of the call.
    pub app: String,
    pub facts: &'a Value,
    /// What the last call did that an app's dialog may ask to confirm.
    pub confirming: Option<&'a Confirm>,
}

impl Win<'_> {
    pub fn judgement(&self, title: &str, effects: &[Effect]) -> Judgement {
        let j = Judgement::new(title, &self.app, effects);
        let w = text(self.facts, "window");
        if w.is_empty() { j } else { j.fact("Window", w) }
    }
}

/// Programs a double-click or Enter would start: nobody can say what they do.
const RUNS: &[&str] = &[
    "exe", "bat", "cmd", "com", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "msi", "msp", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "scr", "pif", "lnk", "url", "website", "hta", "cpl", "reg", "jar", "appref-ms", "application", "chm", "docm", "dotm", "xlsm", "xltm", "xlam", "pptm", "potm", "ppam", "iso", "img", "vhd", "vhdx", "py", "pyw", "sh", "settingcontent-ms", "library-ms", "search-ms", "scf", "inf", "msc", "gadget", "diagcab", "rdp",
];

/// Whether a double-click in Explorer opens something nobody can name: a name with no extension
/// (Explorer hides the known ones) that the driver does not call a folder.
fn hidden_kind(c: &Value, w: &Win) -> bool {
    let name = [text(c, "path"), text(c, "name")].into_iter().find(|p| !p.is_empty()).unwrap_or("");
    let folder = c["folder"].as_bool() == Some(true) || matches!(text(c, "kind"), "folder" | "drive") || text(c, "role") == "treeitem";
    w.app == "explorer" && !name.is_empty() && !base(name).contains('.') && !folder
}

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

pub(crate) fn judge(call: &Proposed, facts: &Value, last_app: &str, confirming: Option<&Confirm>) -> Judgement {
    let a = &call.args;
    let mut app = app_place(a, facts);
    if app.is_empty() && call.tool != "computer_apps" {
        app = last_app.to_owned();
    }
    let w = Win { app, facts, confirming };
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
    if let Some(j) = in_dialog(c, shown, &title, w) {
        return with(j);
    }
    if matches!(verb, "Double-click" | "Open") && runs(c) {
        return with(w.judgement(&title, &[Effect::Unclear])).fact("Runs", "a program");
    }
    if matches!(verb, "Double-click" | "Open") && hidden_kind(c, w) {
        return with(w.judgement(&title, &[Effect::Unclear])).fact("Opens", "a file whose kind is hidden: it may be a program");
    }
    if role == "hyperlink" {
        let to = text(c, "value");
        return with(w.judgement(&title, &[Effect::Send])).sends(if to.is_empty() { Sends::NotKnown } else { Sends::Text(to.to_owned()) });
    }
    if !reasons(c).is_empty() {
        return with(w.judgement(&title, &[Effect::Send])).sends(Sends::NotKnown);
    }
    let (effect, sends) = effects_of(says(name));
    let j = with(w.judgement(&title, &[effect])).sends(sends);
    // What a Delete button deletes is what is selected: the person is shown it.
    let items: Vec<&str> = w.facts["selection"]["items"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if effect == Effect::Delete && !items.is_empty() {
        return j.fact("Items", &items.join(", "));
    }
    j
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
            if formula_reaches_out(typed) {
                // A formula that fetches an address sends what it is given to that address.
                return w.judgement(&format!("Type a formula into \"{shown}\""), &[Effect::Send]).fact("Box", shown).fact("Formula", typed).sends(Sends::NotKnown);
            }
            w.judgement(&format!("Type into \"{shown}\""), &[Effect::Act]).fact("Box", shown).fact("Text", typed).sends(Sends::Text(typed.to_owned()))
        }
        // Nobody can say where the keys go.
        None => w.judgement("Type where the keyboard is", &[Effect::Unclear]).fact("Text", typed).sends(Sends::Text(typed.to_owned())),
    }
}

/// Whether typed text is a spreadsheet formula that reaches another computer: it names an address,
/// or a function that fetches one.
fn formula_reaches_out(typed: &str) -> bool {
    let t = typed.trim_start();
    if !t.starts_with(['=', '+', '@']) {
        return false;
    }
    let l = t.to_lowercase();
    l.contains("://") || l.contains("\\\\") || ["webservice(", "hyperlink(", "importxml(", "importhtml(", "importdata(", "importfeed(", "importrange(", "image(", "filterxml(", "rtd(", "dde(", "call(", "register("].iter().any(|f| l.contains(f))
}

/// Keys that send what was written, in a mail or chat app.
const SEND_KEYS: &[&str] = &["ctrl+enter", "alt+s", "ctrl+shift+enter"];

/// Keys that only move around: within a box, a list or a sheet.
pub(crate) const MOVES: &[&str] = &["tab", "shift+tab", "up", "down", "left", "right", "home", "end", "pageup", "pagedown", "ctrl+home", "ctrl+end", "ctrl+left", "ctrl+right", "ctrl+up", "ctrl+down", "ctrl+pageup", "ctrl+pagedown", "escape", "shift+up", "shift+down", "shift+left", "shift+right", "shift+home", "shift+end", "ctrl+a", "ctrl+c", "ctrl+shift+left", "ctrl+shift+right", "ctrl+shift+up", "ctrl+shift+down"];

/// Keys that edit or open something inside the app, the same in most apps.
const EDITS: &[&str] = &["backspace", "space", "ctrl+b", "ctrl+i", "ctrl+u", "ctrl+z", "ctrl+y", "ctrl+x", "ctrl+f", "ctrl+h", "ctrl+g", "ctrl+n", "ctrl+o", "ctrl+p", "ctrl+1", "ctrl+9", "ctrl+0", "ctrl+5", "ctrl+shift+l", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "insert", "alt+down", "alt+enter", "shift+f10"];

/// Keys that open a dialog to save under a name: the dialog's Save decides.
const SAVE_AS_KEYS: &[&str] = &["f12", "ctrl+shift+s", "alt+f2"];

/// Keys that close the window or the file: if anything is not saved, the app asks, and that
/// dialog is judged when it opens.
const CLOSES: &[&str] = &["alt+f4", "ctrl+w", "ctrl+f4"];

/// Whether what has the keyboard holds text or cells, where Delete edits rather than deletes.
fn edits_text(control: Option<&Value>, facts: &Value) -> bool {
    let kind = text(&facts["selection"], "kind");
    if !kind.is_empty() {
        return matches!(kind, "text" | "cells");
    }
    control.is_some_and(|c| matches!(text(c, "role"), "edit" | "document" | "dataitem" | "cell" | "text" | "combobox" | "spinner"))
}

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
        Some(c) if !text(c, "name").is_empty() => j.fact("Control", text(c, "name")),
        _ => j,
    };
    let dialog = &w.facts["dialog"];
    // Enter or Space presses something: the dialog's default button, or the control that has the
    // keyboard. Judged as that click.
    if k == "enter" || k == "space" {
        let default = text(dialog, "default");
        if dialog.is_object() && !default.is_empty() && k == "enter" {
            let button = serde_json::json!({"name": default, "role": "button", "inDialog": true});
            return click(&button, "Click", w).fact("Key", k);
        }
        if let Some(c) = control {
            match text(c, "role") {
                "button" | "menuitem" | "hyperlink" | "checkbox" | "radiobutton" | "splitbutton" | "tabitem" => return click(c, "Click", w).fact("Key", k),
                "listitem" | "treeitem" | "dataitem" if k == "enter" && !edits_text(control, w.facts) => return click(c, "Open", w).fact("Key", k),
                _ => {}
            }
        }
        // Enter in a box sends what is in it in a messenger, and may run or submit it elsewhere.
        if k == "enter" && control.is_some_and(|c| matches!(text(c, "role"), "edit" | "document" | "text" | "combobox" | "pane" | "group" | "custom" | "")) && !apps::enter_edits(&w.app) {
            if apps::is_messenger(&w.app) {
                return at(w.judgement(&format!("Press enter in {}: sends what was typed", w.app), &[Effect::Send]).fact("Key", k).sends(Sends::NotKnown));
            }
            return at(w.judgement(&title, &[Effect::Unclear]).fact("Key", k));
        }
        return at(w.judgement(&title, &[if control.is_some() { Effect::Act } else { Effect::Unclear }]).fact("Key", k));
    }
    if SEND_KEYS.contains(&k) && apps::is_messenger(&w.app) {
        return at(w.judgement(&format!("Press {k} in {}: sends what was written", w.app), &[Effect::Send]).fact("Key", k).sends(Sends::NotKnown));
    }
    // In a mail app, Ctrl+D and Delete on a mail in a list delete the mail.
    let mail_row = apps::is_messenger(&w.app) && control.is_some_and(|c| matches!(text(c, "role"), "dataitem" | "listitem" | "treeitem" | "row"));
    if matches!(k, "delete" | "shift+delete" | "ctrl+d") && (mail_row || (k == "ctrl+d" && apps::is_messenger(&w.app) && !edits_text(control, w.facts))) {
        let what = control.map(|c| text(c, "name")).filter(|n| !n.is_empty()).unwrap_or("what is selected");
        return at(w.judgement(&format!("Delete {what}"), &[Effect::Delete]).fact("Key", k).fact("Items", what));
    }
    // Deleting: files go, text or cells are edited.
    if matches!(k, "delete" | "shift+delete" | "ctrl+d") {
        let items: Vec<&str> = w.facts["selection"]["items"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let files = text(&w.facts["selection"], "kind") == "files" || control.is_some_and(|c| matches!(text(c, "role"), "listitem" | "treeitem") && w.app == "explorer");
        if k == "ctrl+d" && !files {
            return at(w.judgement(&title, &[Effect::Act]).fact("Key", k));
        }
        if !files && edits_text(control, w.facts) {
            return at(w.judgement(&title, &[Effect::Change]).fact("Key", k));
        }
        let what = if items.is_empty() { "what is selected".to_owned() } else { items.join(", ") };
        let mut j = w.judgement(&format!("Delete {what}"), &[Effect::Delete]).fact("Key", k).fact("Items", &what);
        if k == "shift+delete" {
            j = j.fact("Permanently", "yes: not to the Recycle Bin");
        }
        return at(j);
    }
    if k == "ctrl+s" {
        // A file that was never saved gets a name first, in a dialog.
        return match w.facts.get("file").map(|f| f.as_str().unwrap_or("")) {
            Some("") => w.judgement("Save (asks for a name)", &[Effect::Act]).fact("Key", k),
            Some(f) => w.judgement(&format!("Save {f}"), &[Effect::Change]).fact("Key", k).fact("File", f),
            None => w.judgement("Save the open file", &[Effect::Change]).fact("Key", k),
        };
    }
    if SAVE_AS_KEYS.contains(&k) {
        return w.judgement("Open Save As", &[Effect::Act]).fact("Key", k);
    }
    if CLOSES.contains(&k) {
        return w.judgement("Close the window", &[Effect::Act]).fact("Key", k);
    }
    if k == "ctrl+v" || k == "shift+insert" {
        // What is pasted is whatever was copied: nobody can say what it carries.
        return at(w.judgement("Paste", &[Effect::Act]).fact("Key", k).sends(Sends::NotKnown));
    }
    let plain = k.chars().count() == 1 || k.strip_prefix("shift+").is_some_and(|l| l.chars().count() == 1);
    let effect = if MOVES.contains(&k) || EDITS.contains(&k) || plain { Effect::Act } else { Effect::Unclear };
    let typed = if plain { k.trim_start_matches("shift+") } else { "" };
    let j = at(w.judgement(&title, &[effect]).fact("Key", k));
    if typed.is_empty() { j } else { j.sends(Sends::Text(typed.to_owned())) }
}

/// Words in a dialog that say what its yes does.
const OVERWRITES: &[&str] = &["already exists", "replace", "overwrite", "มีอยู่แล้ว", "แทนที่", "เขียนทับ"];
const SAVE_CHANGES: &[&str] = &["save changes", "want to save", "save your changes", "บันทึกการเปลี่ยนแปลง"];

/// The file name at the end of a path.
pub(crate) fn base(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// A button of an app's dialog: what it does depends on the dialog. `None` when the control is
/// not in a dialog.
fn in_dialog(c: &Value, shown: &str, title: &str, w: &Win) -> Option<Judgement> {
    let d = &w.facts["dialog"];
    if !d.is_object() || c["inDialog"].as_bool() != Some(true) {
        return None;
    }
    let words = text(d, "text");
    let said = says(shown);
    let is_default = !text(d, "default").is_empty() && text(d, "default").eq_ignore_ascii_case(shown);
    let yes = matches!(said, Some(Says::Yes) | Some(Says::Save) | Some(Says::Replace) | Some(Says::Delete) | Some(Says::Send) | Some(Says::Buy) | Some(Says::Sign)) || (is_default && !matches!(said, Some(Says::No) | Some(Says::DontSave)));
    let j = |effects: &[Effect]| {
        let mut j = w.judgement(title, effects).fact("Dialog", text(d, "title"));
        if !words.is_empty() {
            j = j.fact("It says", words);
        }
        j
    };
    if said == Some(Says::DontSave) {
        return Some(j(&[Effect::Delete]).fact("Lost", "the changes not saved"));
    }
    // Only a button that refuses (No, Cancel, Close) may pass over what the dialog says.
    if said == Some(Says::No) {
        return Some(j(&[Effect::Act]));
    }
    let kind = text(d, "kind").to_ascii_lowercase();
    let dtitle = text(d, "title").to_lowercase();
    // A question: its words say what the yes does. Any button that does not refuse is judged by
    // them, and is unclear when they say nothing known.
    let about = format!("{dtitle} {}", words.to_lowercase());
    let question = || {
        if has_word(&about, OVERWRITES) || said == Some(Says::Replace) {
            confirmed(j(&[Effect::Overwrite]), Effect::Overwrite, words, "", w)
        } else if has_word(&about, DELETE) || said == Some(Says::Delete) {
            confirmed(j(&[Effect::Delete]), Effect::Delete, words, "", w)
        } else if has_word(&about, SAVE_CHANGES) && said == Some(Says::Save) || has_word(&about, SAVE_CHANGES) && is_default {
            j(&[Effect::Change])
        } else if has_word(&about, SEND) || said == Some(Says::Send) {
            j(&[Effect::Send]).sends(Sends::NotKnown)
        } else if said == Some(Says::Buy) {
            j(&[Effect::Buy]).sends(Sends::NotKnown)
        } else if said == Some(Says::Sign) {
            j(&[Effect::Sign]).sends(Sends::NotKnown)
        } else if said == Some(Says::Save) || has_word(&about, SAVE) {
            j(&[Effect::Change])
        } else {
            j(&[Effect::Unclear])
        }
    };
    if !yes {
        return Some(question());
    }
    // The dialog that saves under a name: the file it writes, new or over one that exists.
    let asks_to_replace = has_word(&words.to_lowercase(), OVERWRITES);
    if kind == "save" || kind.is_empty() && has_word(&dtitle, &["save as", "บันทึกเป็น"]) && !asks_to_replace {
        let file = text(d, "file");
        let shown_file = if file.is_empty() { "a name not known" } else { file };
        return Some(match d["exists"].as_bool() {
            Some(true) => confirmed(j(&[Effect::Overwrite]).fact("File", shown_file).fact("Replaces", "a file that exists"), Effect::Overwrite, words, file, w),
            Some(false) => j(&[Effect::Make]).fact("File", shown_file),
            None => j(&[Effect::Make, Effect::Unclear]).fact("File", shown_file).fact("Exists", "not known"),
        });
    }
    if kind == "open" {
        return Some(j(&[Effect::Act]));
    }
    if kind == "print" || has_word(&dtitle, &["print", "พิมพ์"]) {
        return Some(j(&[Effect::Send]).fact("Prints on", text(d, "printer")).sends(Sends::NotKnown));
    }
    Some(question())
}

/// The app asks to confirm what the person just allowed: the same overwrite or deletion, of a
/// file the dialog names. The yes they gave covers it, so it is shown as a step that only
/// confirms; anything else keeps its own effect and asks.
fn confirmed(j: Judgement, effect: Effect, words: &str, file: &str, w: &Win) -> Judgement {
    let Some(c) = w.confirming else { return j };
    let names = |n: &&String| !n.is_empty() && (words.contains(n.as_str()) || (!file.is_empty() && base(file) == n.as_str()));
    if c.app != w.app || c.effect != effect || !c.names.iter().any(|n| names(&n)) {
        return j;
    }
    let mut j = j;
    j.effects = vec![Effect::Act];
    j.fact("Confirms", &c.title)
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
            Sends::Nothing => {}
            // Not known, or a kind this version does not know.
            _ => unknown = true,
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
