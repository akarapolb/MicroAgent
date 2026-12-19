//! One test for each browser finding of the independent safety review in build part 17.3.

use microagent::{Effect, Judged};
use microagent_browser::judge_once;
use serde_json::{json, Value};

fn effects(j: &Judged) -> Vec<Effect> {
    j.judgement.effects.clone()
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
