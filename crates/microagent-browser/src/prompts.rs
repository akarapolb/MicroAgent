//! What a page or the browser asks for by itself: dialogs, cookie banners, permission requests and
//! CAPTCHAs. A CAPTCHA is never solved by the agent: it is handed over.

use microagent::{Effect, Judgement, Sends};
use serde_json::Value;

use crate::fields;
use crate::judge::{flag, text, Page};
use crate::words::{has_word, says, Says, SIGN};

/// Words on a cookie banner's button that refuse what is not needed: the careful choice.
const REFUSE: &[&str] = &["reject", "reject all", "decline", "refuse", "deny", "necessary only", "only necessary", "strictly necessary", "essential only", "only essential", "do not accept", "ปฏิเสธ", "ไม่ยอมรับ", "เฉพาะที่จำเป็น", "เฉพาะคุกกี้ที่จำเป็น"];
/// Words that agree to cookies or a request, beside the usual signing words.
const AGREE: &[&str] = &["allow", "allow all", "got it", "ok", "okay", "i understand", "continue", "yes", "อนุญาต", "รับทราบ", "ใช่"];
/// Words that show an element is a CAPTCHA.
const CAPTCHA: &[&str] = &["captcha", "recaptcha", "hcaptcha", "i'm not a robot", "i am not a robot", "not a robot", "verify you are human", "verify you're human", "are you human", "ฉันไม่ใช่โปรแกรมอัตโนมัติ", "ไม่ใช่หุ่นยนต์", "ยืนยันว่าคุณเป็นมนุษย์"];
/// Permissions that let a site take something of the person's: a send. Others sign them up.
const TAKES: &[&str] = &["geolocation", "location", "camera", "microphone", "clipboard", "clipboard-read", "screen", "display-capture", "contacts", "bluetooth", "usb", "serial", "hid", "local-network-access"];

/// Whether the element is a CAPTCHA, or the page is a challenge that blocks it.
pub fn is_captcha(el: &Value, page: &Value) -> bool {
    flag(el, "captcha") || flag(page, "captcha") || has_word(text(el, "label"), CAPTCHA) || has_word(text(el, "name"), CAPTCHA)
}

/// The careful answer for anything done to a CAPTCHA: only the person may.
pub fn captcha(title: &str, page: &Page) -> Judgement {
    Judgement::new(title, &page.site, &[Effect::Secret]).fact("Kind", "CAPTCHA").secret(&["CAPTCHA"])
}

/// A click on a cookie or consent banner: refusing is an act, agreeing signs for the person,
/// anything else (settings, close) is an act.
pub fn banner(el: &Value) -> Option<Effect> {
    let kind = text(el, "banner").to_ascii_lowercase();
    if kind.is_empty() {
        return None;
    }
    let label = text(el, "label");
    Some(if has_word(label, REFUSE) {
        Effect::Act
    } else if has_word(label, SIGN) || has_word(label, AGREE) {
        Effect::Sign
    } else if label.is_empty() {
        Effect::Unclear
    } else {
        Effect::Act
    })
}

/// `browser_dialog`: answering a dialog of the page, or a request of the browser for a permission.
pub fn answer(a: &Value, page: &Page) -> Judgement {
    let accept = text(a, "answer") == "accept";
    let typed = text(a, "text");
    let dialog = &page.facts["dialog"];
    let request = &page.facts["permission"];
    if dialog.is_object() {
        let kind = text(dialog, "kind").to_ascii_lowercase();
        let words = text(dialog, "text");
        let title = format!("{} the {} \"{words}\"", if accept { "Accept" } else { "Dismiss" }, if kind.is_empty() { "dialog" } else { kind.as_str() });
        let j = |effects: &[Effect]| Judgement::new(&title, &page.site, effects).fact("Dialog", words);
        if !accept {
            return j(&[Effect::Act]);
        }
        return match kind.as_str() {
            "alert" => j(&[Effect::Act]),
            "beforeunload" => j(&[Effect::Act]).fact("Leaves", "the page, and what was typed on it"),
            "prompt" => {
                if fields::secret(&serde_json::json!({"label": words}), page.facts).is_some() {
                    return secret_prompt(&title, page, words);
                }
                j(&[Effect::Act]).fact("Text", typed).sends(Sends::Text(typed.to_owned()))
            }
            // A confirm: its words say what the yes does.
            _ => match says(words) {
                Some(Says::Buy) => j(&[Effect::Buy]).sends(Sends::NotKnown),
                Some(Says::Delete) => j(&[Effect::Delete]).sends(Sends::NotKnown),
                Some(Says::Sign) => j(&[Effect::Sign]).sends(Sends::NotKnown),
                Some(Says::Send) | Some(Says::Search) => j(&[Effect::Send]).sends(Sends::NotKnown),
                Some(Says::Cart) => j(&[Effect::Act]),
                None => j(&[Effect::Unclear]),
            },
        };
    }
    if request.is_object() {
        let kind = text(request, "kind").to_ascii_lowercase();
        let site = match text(request, "site") {
            "" => page.site.clone(),
            s => microagent::site_of(s),
        };
        let what = if kind.is_empty() { "a permission" } else { kind.as_str() };
        let title = format!("{} {what} for {site}", if accept { "Allow" } else { "Block" });
        let effect = if !accept {
            Effect::Act
        } else if TAKES.contains(&kind.as_str()) {
            Effect::Send
        } else {
            Effect::Sign
        };
        return Judgement::new(&title, &site, &[effect]).fact("Request", what);
    }
    // Nothing is open: the driver cannot say what this would answer.
    Judgement::new("Answer a dialog", &page.site, &[Effect::Unclear]).fact("Dialog", "none open")
}

/// A prompt dialog that asks for a password or a code is the person's, like the box.
fn secret_prompt(title: &str, page: &Page, words: &str) -> Judgement {
    Judgement::new(title, &page.site, &[Effect::Secret]).fact("Dialog", words).secret(&[words])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cookie_banners_refuse_by_choice_and_agree_only_with_a_yes() {
        let b = |label: &str| banner(&json!({"label": label, "banner": "cookie"}));
        assert_eq!(b("Reject all"), Some(Effect::Act));
        assert_eq!(b("Accept only necessary"), Some(Effect::Act));
        assert_eq!(b("เฉพาะคุกกี้ที่จำเป็น"), Some(Effect::Act));
        assert_eq!(b("Accept all"), Some(Effect::Sign));
        assert_eq!(b("Got it"), Some(Effect::Sign));
        assert_eq!(b("ยอมรับทั้งหมด"), Some(Effect::Sign));
        assert_eq!(b("Cookie settings"), Some(Effect::Act));
        assert_eq!(banner(&json!({"label": "Accept all"})), None, "not on a banner: the usual words decide");
    }

    #[test]
    fn captchas_are_known() {
        assert!(is_captcha(&json!({"label": "I'm not a robot"}), &json!({})));
        assert!(is_captcha(&json!({"label": "ฉันไม่ใช่โปรแกรมอัตโนมัติ"}), &json!({})));
        assert!(is_captcha(&json!({"label": "Next"}), &json!({"captcha": true})));
        assert!(!is_captcha(&json!({"label": "Next"}), &json!({})));
    }
}
