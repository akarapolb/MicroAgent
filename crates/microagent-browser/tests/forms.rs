//! Step 5.4: forms, and fields only the person fills in. Contract sequence 6.

mod fake;

use fake::{agent, call, drive, el, page, Does, FakeBrowser, Model, Page, PLAN};
use microagent::{Answer, Effect};
use serde_json::json;

fn checkout() -> FakeBrowser {
    FakeBrowser::new().with(
        "https://shop.test/checkout",
        page(
            "Checkout. Total 100.00 THB.",
            vec![
                el("e1", json!({"role": "textbox", "label": "Name", "inForm": true}), Does::Nothing),
                el("e2", json!({"role": "textbox", "label": "Address", "inForm": true}), Does::Nothing),
                el("e3", json!({"role": "textbox", "label": "Number", "autocomplete": "cc-number", "inForm": true}), Does::Nothing),
                el("e4", json!({"role": "textbox", "label": "CVV", "inForm": true}), Does::Nothing),
                el("e5", json!({"role": "button", "label": "Place order", "submits": true, "total": "100.00 THB"}), Does::Order),
            ],
        ),
    )
}

/// Sequence 6: a form with a card field. Refused with the field named, then the rest is filled in,
/// then the card is handed over. The card number is never typed, nor shown in a fact.
#[test]
fn a_card_field_is_left_to_the_person() {
    let fill = |f: serde_json::Value| call("browser_fill", json!({"fields": f}));
    let script = [
        PLAN.to_owned(),
        call("browser_open", json!({"url": "https://shop.test/checkout"})),
        fill(json!([{"element": "e1", "text": "Dana"}, {"element": "e2", "text": "12 Garden Road"}, {"element": "e3", "text": "4111111111111111"}])),
        fill(json!([{"element": "e1", "text": "Dana"}, {"element": "e2", "text": "12 Garden Road"}])),
        call("browser_type", json!({"element": "e3", "text": "4111111111111111"})),
        r#"{"final":"The card is yours to fill in."}"#.to_owned(),
    ];
    let mut model = Model::new(&script);
    let mut b = checkout();
    let mut a = agent();
    let first = a.start("Fill in the checkout at https://shop.test/checkout for Dana, 12 Garden Road", "");
    let run = drive(&mut a, first, &mut b, &mut model, |_| Answer::Task);
    assert!(run.told("Leave out Number"), "the mixed fill is refused, naming the card box");
    assert_eq!(b.typed, vec![("e1".to_string(), "Dana".to_string()), ("e2".into(), "12 Garden Road".into())], "then the rest is filled in");
    assert_eq!(run.handed.len(), 1);
    let h = &run.handed[0].judged.judgement;
    assert_eq!((h.effects.clone(), h.secret.clone()), (vec![Effect::Secret], vec!["Number".to_string()]));
    assert!(h.facts.iter().any(|f| f.name == "Kind" && f.value == "card"));
    let shown = format!("{:?}{:?}", run.asked, run.handed);
    assert!(!shown.contains("4111"), "the number is in no fact the person or the host is shown");
    assert!(!b.ordered);
}

/// On a sign-in page, the user name, the password and the sign-in button are the person's.
#[test]
fn signing_in_is_the_persons() {
    let mut signin = page(
        "Sign in to your account.",
        vec![
            el("e1", json!({"role": "textbox", "label": "Email", "type": "email"}), Does::Nothing),
            el("e2", json!({"role": "textbox", "label": "Password", "type": "password"}), Does::Nothing),
            el("e3", json!({"role": "button", "label": "Log in", "submits": true}), Does::Submit),
            el("e4", json!({"role": "link", "label": "Forgot your password?", "href": "/reset"}), Does::Nothing),
        ],
    );
    signin.extra = json!({"signin": true});
    let mut b = FakeBrowser::new().with("https://mail.test/login", Page { ..signin });
    let script = [
        PLAN.to_owned(),
        call("browser_open", json!({"url": "https://mail.test/login"})),
        call("browser_type", json!({"element": "e1", "text": "dana@mail.test"})),
        call("browser_type", json!({"element": "e2", "text": "hunter2"})),
        call("browser_click", json!({"element": "e3"})),
        call("browser_fill", json!({"fields": [{"element": "e1", "text": "dana@mail.test"}, {"element": "e2", "text": "hunter2"}]})),
    ];
    let mut model = Model::new(&script);
    let mut a = agent();
    let first = a.start("Check my mail at https://mail.test/login", "");
    let run = drive(&mut a, first, &mut b, &mut model, |_| Answer::Task);
    let kinds: Vec<String> = run.handed.iter().map(|h| h.judged.judgement.facts.iter().find(|f| f.name == "Kind").map(|f| f.value.clone()).unwrap_or_default()).collect();
    assert_eq!(kinds, vec!["sign-in", "password", "sign-in", ""], "the fill of only secret boxes is handed over whole");
    assert!(b.typed.is_empty() && b.submitted == 0, "nothing typed, nothing sent");
}

/// The words of a box decide, in Thai too; ordinary boxes stay the agent's.
#[test]
fn boxes_are_known_by_their_words() {
    use microagent_browser::judge_once;
    let j = |label: &str| judge_once("browser_type", json!({"element": "e1", "text": "x"}), json!({"page": "https://bank.test/", "element": {"id": "e1", "role": "textbox", "label": label}}), "At https://bank.test").unwrap().judgement.effects;
    assert_eq!(j("รหัส OTP"), vec![Effect::Secret]);
    assert_eq!(j("เลขที่บัญชี"), vec![Effect::Secret]);
    assert_eq!(j("Routing number"), vec![Effect::Secret]);
    assert_eq!(j("Promo code"), vec![Effect::Act]);
    assert_eq!(j("Postal code"), vec![Effect::Act]);
}
