//! Boxes only the person fills in: passwords, codes, card and bank details, identity numbers, and
//! the user-name box of a sign-in window. Typing there is handed over, never done.

use microagent_browser::{secret_field, signs_in};
use serde_json::{json, Value};

/// A control as the browser's rules read an element: its name is its label.
fn as_element(c: &Value) -> Value {
    let s = |k: &str| c[k].as_str().unwrap_or("");
    let mut el = json!({"label": s("name"), "name": s("automationId"), "placeholder": s("helpText")});
    if c["password"].as_bool() == Some(true) {
        el["type"] = json!("password");
    }
    if let Some(k) = c["sensitive"].as_str() {
        el["sensitive"] = json!(k);
    }
    el
}

/// Why only the person may type into this control, or `None` when the agent may: `password`,
/// `code`, `card`, `bank`, `identity`, `sign-in` or `CAPTCHA`. `window` holds the window's facts,
/// with `signin: true` on a sign-in window.
pub fn secret(control: &Value, window: &Value) -> Option<&'static str> {
    secret_field(&as_element(control), window)
}

/// Whether a click on this control signs in, on a sign-in window: the person does that.
pub(crate) fn sign_in(control: &Value, window: &Value) -> bool {
    signs_in(&as_element(control), window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_own_word_and_the_names() {
        let w = json!({});
        assert_eq!(secret(&json!({"name": "", "role": "edit", "password": true}), &w), Some("password"), "UI Automation's IsPassword");
        assert_eq!(secret(&json!({"name": "PIN", "role": "edit"}), &w), Some("password"));
        assert_eq!(secret(&json!({"name": "รหัส OTP", "role": "edit"}), &w), Some("code"));
        assert_eq!(secret(&json!({"name": "Card number", "role": "edit"}), &w), Some("card"));
        assert_eq!(secret(&json!({"name": "Account", "role": "edit", "sensitive": "bank"}), &w), Some("bank"));
        assert_eq!(secret(&json!({"name": "File name:", "role": "edit"}), &w), None);
        assert_eq!(secret(&json!({"name": "Name Box", "role": "edit"}), &w), None);
        let signin = json!({"signin": true});
        assert_eq!(secret(&json!({"name": "Email", "role": "edit"}), &signin), Some("sign-in"));
        assert!(sign_in(&json!({"name": "Sign in", "role": "button"}), &signin));
    }
}
