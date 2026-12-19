//! Fixes from the part 17 safety review for the computer crate.

use microagent::Effect;
use microagent_computer::judge_once;
use serde_json::{json, Value};

fn in_dialog(text: &str, button: &str) -> Value {
    json!({
        "app": "outlook",
        "window": "Mailbox - Outlook",
        "dialog": {"title": "Outlook", "text": text},
        "control": {"name": button, "role": "button", "inDialog": true}
    })
}

fn effects(text: &str, button: &str) -> Vec<Effect> {
    let j = judge_once("computer_click_control", json!({"app": "outlook", "control": button}), in_dialog(text, button), "").unwrap();
    j.judgement.effects
}

#[test]
fn c2_a_dialog_button_is_judged_by_the_dialogs_words() {
    // A button whose own words say nothing takes the dialog's meaning.
    assert_eq!(effects("This will permanently delete the mailbox. Continue?", "Proceed"), vec![Effect::Delete]);
    assert_eq!(effects("This will permanently delete the mailbox. Continue?", "Continue"), vec![Effect::Delete]);
    assert_ne!(effects("Send this message to 40 people?", "OK"), vec![Effect::Act]);
    // Only a plain no stays a plain act.
    assert_eq!(effects("This will permanently delete the mailbox. Continue?", "Cancel"), vec![Effect::Act]);
}
