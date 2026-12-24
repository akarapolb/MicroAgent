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
/// Words of a box's `name` that pages use for card numbers and codes: `cc_number`, `cardnumber`, `otp`.
const NAME_HINTS: &[&str] = &["cc", "ccnum", "ccnumber", "cardnumber", "card number", "cardno", "card", "pan", "cvc", "cvv", "otp", "totp", "mfa", "2fa", "pin", "passcode"];
/// Words beside a short number box that make it an ordinary number, not a code.
const PLAIN_NUMBER: &[&str] = &["postal", "zip", "postcode", "post code", "quantity", "qty", "amount", "price", "age", "year", "month", "day", "phone", "mobile", "tel", "house", "room", "floor", "count", "promo", "coupon", "discount", "รหัสไปรษณีย์", "จำนวน", "ราคา", "เบอร์"];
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
    let plain = has_word(&words, PLAIN_NUMBER);
    // A name the page gave it for a card number or a code.
    let name = text(el, "name").replace(['_', '-', '.', '[', ']'], " ");
    if !plain && has_word(&name, NAME_HINTS) {
        return Some(if has_word(&name, &["otp", "totp", "mfa", "2fa", "pin", "passcode"]) { "code" } else { "card" });
    }
    // A placeholder that shows a card number: groups of digits, 13 to 19 in all.
    let ph = text(el, "placeholder");
    let digits = ph.chars().filter(char::is_ascii_digit).count();
    if (13..=19).contains(&digits) && ph.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-') {
        return Some("card");
    }
    // A code by its words: "Enter the 6-digit code", "รหัส 6 หลัก", split boxes "Digit 1" to "Digit 6".
    let lower = crate::words::plain(&words);
    if !plain && ((lower.contains("code") && (lower.contains("digit") || lower.contains("verif") || lower.contains("sent") || lower.contains("sms"))) || (lower.contains("รหัส") && lower.contains("หลัก")) || has_word(&lower, &["digit"])) {
        return Some("code");
    }
    // A short box for digits only, that says nothing of being an ordinary number.
    let numeric = text(el, "inputmode").eq_ignore_ascii_case("numeric") || text(el, "pattern").contains("[0-9]") || text(el, "pattern").contains("\\d");
    let short = el["maxlength"].as_u64().or_else(|| text(el, "maxlength").parse().ok()).is_some_and(|n| (1..=8).contains(&n));
    if numeric && short && !plain {
        return Some("code");
    }
    if flag(page, "signin") && has_word(&words, SIGNIN_BOX) {
        return Some("sign-in");
    }
    None
}

/// What typed text itself says: a card number (13 to 19 digits that pass the Luhn check) is the
/// person's to type, whatever the box is called.
pub fn secret_typed(typed: &str) -> Option<&'static str> {
    if !typed.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-') {
        return None;
    }
    let d: Vec<u32> = typed.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&d.len()) {
        return None;
    }
    let sum: u32 = d.iter().rev().enumerate().map(|(i, &x)| if i % 2 == 1 { if x * 2 > 9 { x * 2 - 9 } else { x * 2 } } else { x }).sum();
    sum.is_multiple_of(10).then_some("card")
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
        assert_eq!(k(json!({"label": "", "name": "cc_number"})), Some("card"), "a card's name is enough (review B4)");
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
