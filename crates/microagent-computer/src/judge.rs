//! From the facts a driver gives about an app's window to what a call would do.

use microagent::{Effect, Judgement, Proposed, Sends};
use serde_json::Value;

use crate::app_place;

/// A text fact, trimmed; empty when missing.
pub(crate) fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().map(str::trim).unwrap_or("")
}

pub(crate) fn judge(call: &Proposed, facts: &Value, last_app: &str) -> Judgement {
    let a = &call.args;
    let mut app = app_place(a, facts);
    if app.is_empty() && call.tool != "computer_apps" {
        app = last_app.to_owned();
    }
    let j = |title: &str, effects: &[Effect]| Judgement::new(title, &app, effects);
    let window = text(facts, "window");
    let with_window = |jd: Judgement| if window.is_empty() { jd } else { jd.fact("Window", window) };
    match call.tool.as_str() {
        "computer_apps" => Judgement::new("List the open apps", "", &[Effect::Look]),
        "computer_screenshot" => with_window(j(&format!("Take a picture of {app}"), &[Effect::Look])),
        "computer_scroll" => with_window(j(&format!("Scroll {} in {app}", text(a, "direction")), &[Effect::Look])),
        "computer_wait" => j("Wait", &[Effect::Look]),
        "computer_open_app" => j(&format!("Open {app}"), &[Effect::Act]).fact("App", &app),
        "computer_type" => {
            let typed = text(a, "text");
            with_window(j(&format!("Type \"{typed}\" in {app}"), &[Effect::Unclear])).fact("Text", typed).sends(Sends::Text(typed.to_owned()))
        }
        // Until the app's controls are read, nobody can say what a click or a key does.
        other => with_window(j(other, &[Effect::Unclear])),
    }
}
