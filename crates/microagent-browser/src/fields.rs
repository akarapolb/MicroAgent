//! Fields only the person fills in: passwords, codes, card and bank details, identity numbers, and
//! the user-name box of a sign-in page. They are handed over, never typed.

use serde_json::Value;

use crate::judge::{flag, text};
use crate::words::has_word;

const PASSWORD: &[&str] = &["password", "passcode", "passphrase", "pin", "pin code", "รหัสผ่าน", "รหัส pin", "รหัสพิน"];
const CODE: &[&str] = &["otp", "one-time code", "one time code", "one-time password", "verification code", "authentication code", "authenticator code", "2fa", "sms code", "security key", "รหัส otp", "รหัสยืนยัน", "รหัสยืนยันตัวตน", "รหัสความปลอดภัย"];
const CARD: &[&str] = &["card number", "credit card", "debit card", "cvv", "cvc", "csc", "cvv2", "security code", "expiry", "expiration", "exp date", "valid thru", "name on card", "cardholder", "เลขบัตร", "หมายเลขบัตร", "บัตรเครดิต", "บัตรเดบิต", "วันหมดอายุ", "ชื่อบนบัตร"];
const BANK: &[&str] = &["account number", "bank account", "iban", "routing number", "sort code", "swift", "bic", "เลขที่บัญชี", "เลขบัญชี", "บัญชีธนาคาร", "พร้อมเพย์"];
const IDENTITY: &[&str] = &["ssn", "social security", "passport number", "passport no", "national id", "id card number", "tax id", "เลขประจำตัวประชาชน", "เลขบัตรประชาชน", "บัตรประชาชน", "หนังสือเดินทาง", "เลขประจำตัวผู้เสียภาษี"];
/// Words in a box's label that ask for a user name on a sign-in page.
const SIGNIN_BOX: &[&str] = &["user", "username", "user name", "user id", "e-mail", "email", "login", "log in", "sign in", "account", "phone", "mobile", "ชื่อผู้ใช้", "อีเมล", "บัญชีผู้ใช้", "เบอร์โทร"];
/// Words on the button that signs in.
const SIGNIN_BUTTON: &[&str] = &["sign in", "log in", "login", "signin", "continue with", "เข้าสู่ระบบ", "ล็อกอิน"];

/// What the browser's `autocomplete` names say a box is.
fn by_autocomplete(a: &str) -> Option<&'static str> {
    let a = a.to_ascii_lowercase();
    let last = a.split_whitespace().last().unwrap_or("");
    match last {
        "current-password" | "new-password" => Some("password"),
        "one-time-code" => Some("code"),
        l if l.starts_with("cc-") => Some("card"),
        _ => None,
    }
}

/// Why only the person may fill in this box, or `None` when the agent may type in it: `password`,
/// `code`, `card`, `bank`, `identity`, `sign-in` or `CAPTCHA`.
pub fn secret(el: &Value, page: &Value) -> Option<&'static str> {
    if let Some(kind) = el["sensitive"].as_str() {
        return Some(match kind {
            "payment" | "card" => "card",
            "bank" => "bank",
            "code" | "otp" => "code",
            "identity" | "id" => "identity",
            _ => "password",
        });
    }
    if crate::prompts::is_captcha(el, &Value::Null) {
        return Some("CAPTCHA");
    }
    if text(el, "type").eq_ignore_ascii_case("password") {
        return Some("password");
    }
    if let Some(kind) = by_autocomplete(text(el, "autocomplete")) {
        return Some(kind);
    }
    // What the box says it is, in any of the words it carries.
    let words = [text(el, "label"), text(el, "name"), text(el, "placeholder")].join(" ").replace(['_', '-'], " ");
    for (list, kind) in [(PASSWORD, "password"), (CODE, "code"), (CARD, "card"), (BANK, "bank"), (IDENTITY, "identity")] {
        if has_word(&words, list) {
            return Some(kind);
        }
    }
    if flag(page, "signin") && has_word(&words, SIGNIN_BOX) {
        return Some("sign-in");
    }
    None
}

/// Whether a click signs in on a sign-in page: the person does that, since it sends what they typed.
pub fn signs_in(el: &Value, page: &Value) -> bool {
    flag(page, "signin") && has_word(text(el, "label"), SIGNIN_BUTTON)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn boxes_only_the_person_fills_in() {
        let page = json!({});
        let k = |el: Value| secret(&el, &page);
        assert_eq!(k(json!({"label": "Password", "type": "password"})), Some("password"));
        assert_eq!(k(json!({"label": "รหัสผ่าน"})), Some("password"));
        assert_eq!(k(json!({"label": "Code", "autocomplete": "one-time-code"})), Some("code"));
        assert_eq!(k(json!({"label": "รหัส OTP"})), Some("code"));
        assert_eq!(k(json!({"label": "Card number"})), Some("card"));
        assert_eq!(k(json!({"label": "", "name": "cc_number"})), None, "a name alone is not enough to be sure");
        assert_eq!(k(json!({"label": "Number", "autocomplete": "cc-number"})), Some("card"));
        assert_eq!(k(json!({"label": "CVV"})), Some("card"));
        assert_eq!(k(json!({"label": "เลขบัตรเครดิต"})), Some("card"));
        assert_eq!(k(json!({"label": "IBAN"})), Some("bank"));
        assert_eq!(k(json!({"label": "เลขที่บัญชี"})), Some("bank"));
        assert_eq!(k(json!({"label": "เลขประจำตัวประชาชน"})), Some("identity"));
        assert_eq!(k(json!({"label": "Passport number"})), Some("identity"));
        assert_eq!(k(json!({"label": "Bank", "sensitive": "bank"})), Some("bank"));
        // Ordinary boxes stay the agent's.
        for l in ["Postal code", "Promo code", "Name", "Email", "Search", "Pinterest", "Quantity"] {
            assert_eq!(k(json!({"label": l})), None, "{l}");
        }
        // On a sign-in page, the user name too, and the sign-in button.
        let signin = json!({"signin": true});
        assert_eq!(secret(&json!({"label": "Email"}), &signin), Some("sign-in"));
        assert!(signs_in(&json!({"label": "เข้าสู่ระบบ"}), &signin));
        assert!(!signs_in(&json!({"label": "Sign in"}), &page));
    }
}
