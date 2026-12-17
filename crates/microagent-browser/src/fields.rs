//! Fields only the person fills in.

use serde_json::Value;

use crate::judge::{flag, text};
use crate::words::has_word;

/// Words in a box's label that ask for a user name on a sign-in page.
const SIGNIN_BOX: &[&str] = &["user", "username", "user name", "e-mail", "email", "login", "log in", "sign in", "account", "phone", "ชื่อผู้ใช้", "อีเมล", "บัญชี"];

/// Why only the person may fill in this box, or `None` when the agent may type in it.
pub fn secret(el: &Value, page: &Value) -> Option<&'static str> {
    if let Some(kind) = el["sensitive"].as_str() {
        return Some(match kind {
            "payment" | "card" => "card",
            "bank" => "bank",
            "code" | "otp" => "code",
            _ => "password",
        });
    }
    if text(el, "type").eq_ignore_ascii_case("password") {
        return Some("password");
    }
    if flag(page, "signin") && has_word(text(el, "label"), SIGNIN_BOX) {
        return Some("sign-in");
    }
    None
}
