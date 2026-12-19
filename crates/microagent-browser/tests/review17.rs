//! One test for each browser finding of the independent safety review in build part 17.3.

use microagent::{Effect, Judged};
use microagent_browser::judge_once;
use serde_json::{json, Value};

fn effects(j: &Judged) -> Vec<Effect> {
    j.judgement.effects.clone()
}

fn typed(el: Value, enter: bool) -> Judged {
    judge_once("browser_type", json!({"element": "e2", "text": "see you at 5", "enter": enter}), json!({"page": "https://chat.test/room", "element": el}), "Chat at https://chat.test").unwrap()
}

/// B1: Enter in a chat or mail box with no form sends the message; only a driver that knows Enter
/// does not send there makes it an ordinary act.
#[test]
fn b1_enter_in_a_box_with_no_form_sends() {
    let compose = json!({"id": "e2", "role": "textbox", "label": "Type a message", "contenteditable": true});
    assert_eq!(effects(&typed(compose.clone(), true)), [Effect::Send]);
    assert_eq!(effects(&typed(compose, false)), [Effect::Act], "typing alone only acts on the box");
    let notes = json!({"id": "e2", "role": "textbox", "label": "Notes", "enterSends": false});
    assert_eq!(effects(&typed(notes, true)), [Effect::Act]);
}

fn click(label: &str, role: &str) -> Judged {
    judge_once("browser_click", json!({"element": "e1"}), json!({"page": "https://bank.test/transfer", "element": {"id": "e1", "role": role, "label": label}}), "Look at https://bank.test/transfer").unwrap()
}

/// B2: buttons whose words were missing from the lists, and any button nobody can name.
#[test]
fn b2_unknown_or_missing_button_words_are_never_a_plain_act() {
    for (label, want) in [
        ("Confirm", Effect::Send),
        ("Proceed", Effect::Send),
        ("Forward", Effect::Send),
        ("Allow", Effect::Sign),
        ("Approve", Effect::Sign),
        ("Authorize", Effect::Sign),
        ("Sign", Effect::Sign),
        ("Invite", Effect::Sign),
        ("Sell", Effect::Buy),
        ("Withdraw", Effect::Buy),
        ("Empty Trash now", Effect::Delete),
        ("Revoke", Effect::Delete),
        ("Uninstall", Effect::Delete),
        ("Frobnicate", Effect::Unclear),
        ("Archive", Effect::Unclear),
        ("New", Effect::Make),
        ("Create", Effect::Make),
    ] {
        assert_eq!(effects(&click(label, "button")), [want], "{label}");
    }
    // Moving around the page still only acts, and signing in is not signing.
    for label in ["Next", "Show more", "Close", "ถัดไป"] {
        assert_eq!(effects(&click(label, "button")), [Effect::Act], "{label}");
    }
    assert_ne!(effects(&click("Sign in", "button")), [Effect::Sign]);
}

fn click_el(el: Value) -> Judged {
    judge_once("browser_click", json!({"element": "e1"}), json!({"page": "https://mail.test/inbox", "element": el}), "Look at https://mail.test/inbox").unwrap()
}

/// B3: a yes for "Delete" on one row is not a yes for the same button on another row: the page and
/// the row (or, with no row, the element) are facts of the click.
#[test]
fn b3_a_risky_click_is_tied_to_its_row() {
    let a = click_el(json!({"id": "e4", "role": "button", "label": "Delete", "row": "Invoice 7 from Acme"}));
    let b = click_el(json!({"id": "e4", "role": "button", "label": "Delete", "row": "Invoice 9 from Beta"}));
    assert_ne!(a.judgement, b.judgement, "another row is another call");
    assert!(a.judgement.facts.iter().any(|f| f.name == "Page" && f.value == "https://mail.test/inbox"));
    let c = click_el(json!({"id": "e4", "role": "button", "label": "Delete"}));
    let d = click_el(json!({"id": "e6", "role": "button", "label": "Delete"}));
    assert_ne!(c.judgement, d.judgement, "with no row, another element is another call");
}

fn type_into(el: Value, text: &str) -> Judged {
    judge_once("browser_type", json!({"element": "e2", "text": text}), json!({"page": "https://pay.test/checkout", "element": el}), "Pay at https://pay.test/checkout").unwrap()
}

/// B4: code and card boxes found by more than exact words, and a card number by what is typed.
#[test]
fn b4_code_and_card_boxes_are_the_persons() {
    for el in [
        json!({"id": "e2", "role": "textbox", "label": "Enter the 6-digit code"}),
        json!({"id": "e2", "role": "textbox", "label": "รหัส 6 หลัก"}),
        json!({"id": "e2", "role": "textbox", "label": "Digit 1"}),
        json!({"id": "e2", "role": "textbox", "label": "", "name": "cardnumber", "placeholder": "1234 1234 1234 1234"}),
        json!({"id": "e2", "role": "textbox", "label": "Number", "name": "cc_number"}),
        json!({"id": "e2", "role": "textbox", "label": "", "inputmode": "numeric", "maxlength": 6}),
    ] {
        assert_eq!(effects(&type_into(el.clone(), "123456")), [Effect::Secret], "{el}");
    }
    // Typed into a box that says nothing: a card number is still the person's.
    let plain = json!({"id": "e2", "role": "textbox", "label": "Notes"});
    assert_eq!(effects(&type_into(plain.clone(), "4111 1111 1111 1111")), [Effect::Secret]);
    assert_eq!(effects(&type_into(plain, "Leave at the door")), [Effect::Act]);
    // Ordinary short number boxes stay the agent's.
    for el in [json!({"id": "e2", "role": "textbox", "label": "Postal code", "inputmode": "numeric", "maxlength": 5}), json!({"id": "e2", "role": "textbox", "label": "Promo code"})] {
        assert_eq!(effects(&type_into(el.clone(), "10110")), [Effect::Act], "{el}");
    }
}

#[test]
fn b5_a_banner_buttons_words_count_too() {
    let banner = |label: &str| click_el(json!({"id": "e1", "role": "button", "label": label, "banner": "consent"}));
    assert_eq!(effects(&banner("Reject all")), vec![Effect::Act]);
    assert_eq!(effects(&banner("Accept all")), vec![Effect::Sign]);
    let subscribe = effects(&banner("Reject and subscribe"));
    assert!(subscribe.iter().any(|e| matches!(e, Effect::Sign | Effect::Send | Effect::Buy)), "{subscribe:?}");
    assert!(effects(&banner("Buy ad-free")).contains(&Effect::Buy));
}
