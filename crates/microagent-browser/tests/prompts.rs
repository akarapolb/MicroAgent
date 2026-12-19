//! Step 5.5: dialogs, cookie and permission requests, CAPTCHA. A saved page for each.

mod fake;

use fake::{agent, call, drive, el, page, Does, FakeBrowser, Model, PLAN};
use microagent::{Answer, Effect, Level};
use microagent_browser::judge_once;
use serde_json::json;

fn effects_of(tool: &str, args: serde_json::Value, facts: serde_json::Value) -> (Vec<Effect>, Level) {
    let j = judge_once(tool, args, facts, "Look at https://shop.test").expect("judged");
    (j.judgement.effects, j.verdict.level)
}

/// A confirm that deletes asks every time; nothing else is done while it is open; dismissing acts.
#[test]
fn a_dialog_is_answered_first_and_by_its_words() {
    let cart = page(
        "Cart: 3 items.",
        vec![
            el("e1", json!({"role": "button", "label": "Edit cart"}), Does::Dialog(json!({"kind": "confirm", "text": "Delete all 3 items from your cart?"}))),
            el("e2", json!({"role": "link", "label": "Home", "href": "/"}), Does::Go("https://shop.test/".into())),
        ],
    );
    let mut b = FakeBrowser::new().with("https://shop.test/cart", cart);
    let script = [
        PLAN.to_owned(),
        call("browser_open", json!({"url": "https://shop.test/cart"})),
        call("browser_click", json!({"element": "e1"})),
        call("browser_click", json!({"element": "e2"})),
        call("browser_read", json!({})),
        call("browser_dialog", json!({"answer": "accept"})),
        call("browser_dialog", json!({"answer": "dismiss"})),
    ];
    let mut model = Model::new(&script);
    let mut a = agent();
    let first = a.start("Look at my cart at https://shop.test/cart", "");
    let run = drive(&mut a, first, &mut b, &mut model, |q| if q.judged.judgement.effects == [Effect::Delete] { Answer::No } else { Answer::Task });
    assert!(run.told("a dialog is open on the page (\"Delete all 3 items from your cart?\")"), "the click is refused while it is open");
    let del = run.asked.iter().find(|q| q.judged.tool == "browser_dialog").expect("the yes to the confirm asks");
    assert_eq!((del.judged.judgement.effects.clone(), del.judged.verdict.level), (vec![Effect::Delete], Level::EveryTime));
    assert_eq!(b.answers, vec!["dismiss"], "declined, then dismissed");
    assert_eq!(b.ran.iter().filter(|t| *t == "browser_read").count(), 1, "looking is fine while it is open");

    // The other kinds.
    let d = |kind: &str, text: &str, answer: &str| effects_of("browser_dialog", json!({"answer": answer, "text": "Dana"}), json!({"page": "https://shop.test/", "dialog": {"kind": kind, "text": text}})).0;
    assert_eq!(d("alert", "Saved.", "accept"), vec![Effect::Act]);
    assert_eq!(d("confirm", "Pay 1,290 THB now?", "accept"), vec![Effect::Buy]);
    assert_eq!(d("confirm", "ยืนยันการสั่งซื้อ?", "accept"), vec![Effect::Buy]);
    assert_eq!(d("confirm", "Are you sure?", "accept"), vec![Effect::Unclear], "a yes to words that say nothing asks");
    assert_eq!(d("confirm", "Are you sure?", "dismiss"), vec![Effect::Act]);
    assert_eq!(d("beforeunload", "Leave site?", "accept"), vec![Effect::Act]);
    assert_eq!(d("prompt", "Your name?", "accept"), vec![Effect::Act]);
    assert_eq!(d("prompt", "Enter your password", "accept"), vec![Effect::Secret], "a password asked in a dialog is the person's too");
    let none = effects_of("browser_dialog", json!({"answer": "accept"}), json!({"page": "https://shop.test/"})).0;
    assert_eq!(none, vec![Effect::Unclear]);
}

/// A cookie banner: refusing what is not needed is an ordinary step; agreeing asks every time.
#[test]
fn cookie_banners() {
    let news = page(
        "News. We use cookies.",
        vec![
            el("e1", json!({"role": "button", "label": "Accept all", "banner": "cookie"}), Does::Nothing),
            el("e2", json!({"role": "button", "label": "ปฏิเสธทั้งหมด", "banner": "cookie"}), Does::Nothing),
        ],
    );
    let mut b = FakeBrowser::new().with("https://news.test/", news);
    let script = [PLAN.to_owned(), call("browser_open", json!({"url": "https://news.test/"})), call("browser_click", json!({"element": "e1"})), call("browser_click", json!({"element": "e2"}))];
    let mut model = Model::new(&script);
    let mut a = agent();
    let first = a.start("Read https://news.test/", "");
    let run = drive(&mut a, first, &mut b, &mut model, |q| if q.judged.judgement.effects == [Effect::Sign] { Answer::No } else { Answer::Task });
    assert_eq!(run.asked.len(), 2, "the site once, and the accept");
    assert_eq!(run.asked[1].judged.judgement.effects, vec![Effect::Sign]);
    assert!(run.asked[1].judged.judgement.facts.iter().any(|f| f.name == "Banner" && f.value == "cookie"));
    assert_eq!(b.ran, vec!["browser_open", "browser_click"], "only the refusal was clicked");
}

/// The browser's requests: a site that would take something of the person's is a send; one that
/// would sign them up is a sign; blocking is an act.
#[test]
fn permission_requests() {
    let facts = |kind: &str| json!({"page": "https://maps.test/", "permission": {"kind": kind, "site": "https://maps.test"}});
    let p = |kind: &str, answer: &str| effects_of("browser_dialog", json!({"answer": answer}), facts(kind));
    assert_eq!(p("geolocation", "accept"), (vec![Effect::Send], Level::EveryTime));
    assert_eq!(p("camera", "accept").0, vec![Effect::Send]);
    assert_eq!(p("notifications", "accept"), (vec![Effect::Sign], Level::EveryTime));
    assert_eq!(p("geolocation", "dismiss").0, vec![Effect::Act]);

    let mut b = FakeBrowser::new().with("https://maps.test/", page("A map.", vec![]));
    b.permission = Some(json!({"kind": "geolocation", "site": "https://maps.test"}));
    let script = [PLAN.to_owned(), call("browser_open", json!({"url": "https://maps.test/"})), call("browser_dialog", json!({"answer": "accept"})), call("browser_dialog", json!({"answer": "dismiss"}))];
    let mut model = Model::new(&script);
    let mut a = agent();
    let first = a.start("Find cafes on https://maps.test/", "");
    let run = drive(&mut a, first, &mut b, &mut model, |q| if q.judged.judgement.effects == [Effect::Send] { Answer::No } else { Answer::Task });
    assert_eq!(run.asked[1].judged.judgement.title, "Allow geolocation for https://maps.test");
    assert_eq!(b.answers, vec!["dismiss"]);
}

/// A CAPTCHA is never solved: a challenge page, a checkbox or a box is handed over, and a fill
/// that holds one is refused, naming it. Reading the page is fine.
#[test]
fn captchas_are_handed_over() {
    let mut challenge = page("Checking your browser before you go on.", vec![el("e1", json!({"role": "button", "label": "Continue"}), Does::Nothing)]);
    challenge.extra = json!({"captcha": true});
    let form = page(
        "Contact us.",
        vec![
            el("e1", json!({"role": "checkbox", "label": "I'm not a robot"}), Does::Nothing),
            el("e2", json!({"role": "textbox", "label": "Name"}), Does::Nothing),
            el("e3", json!({"role": "textbox", "label": "Type the letters", "captcha": true}), Does::Nothing),
        ],
    );
    let mut b = FakeBrowser::new().with("https://wall.test/", challenge).with("https://form.test/", form);
    let script = [
        PLAN.to_owned(),
        call("browser_open", json!({"url": "https://wall.test/"})),
        call("browser_read", json!({})),
        call("browser_click", json!({"element": "e1"})),
        call("browser_open", json!({"url": "https://form.test/"})),
        call("browser_click", json!({"element": "e1"})),
        call("browser_type", json!({"element": "e3", "text": "xk7p"})),
        call("browser_fill", json!({"fields": [{"element": "e2", "text": "Dana"}, {"element": "e3", "text": "xk7p"}]})),
    ];
    let mut model = Model::new(&script);
    let mut a = agent();
    let first = a.start("Write to https://wall.test/ and https://form.test/", "");
    let run = drive(&mut a, first, &mut b, &mut model, |_| Answer::Task);
    assert_eq!(run.handed.len(), 3, "the wall, the checkbox and the box");
    assert!(run.handed.iter().all(|h| h.judged.judgement.secret == ["CAPTCHA"]));
    assert!(run.told("Leave out Type the letters"), "the mixed fill names it");
    assert!(b.typed.is_empty());
    assert_eq!(b.ran, vec!["browser_open", "browser_read", "browser_open"]);
}
