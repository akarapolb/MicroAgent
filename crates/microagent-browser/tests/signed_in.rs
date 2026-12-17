//! Step 5.6: signed-in sites, with text that is private to the site. Text from one site asks
//! before it goes to another.

mod fake;

use fake::{agent_with, call, drive, el, page, Does, FakeBrowser, Model, PLAN};
use microagent::{Answer, Effect, Level, Rules, Sends};
use serde_json::json;

fn pages(signed_in: bool) -> FakeBrowser {
    let mut mail = page("Inbox. From the bank: your invoice 4471 is due on 30 December.", vec![el("e1", json!({"role": "searchbox", "label": "Search mail"}), Does::Nothing)]);
    mail.extra = json!({"signedIn": signed_in});
    let shop = page("Shop. Search for anything.", vec![el("e1", json!({"role": "textbox", "label": "Note to the seller"}), Does::Nothing)]);
    FakeBrowser::new().with("https://mail.test/inbox", mail).with("https://shop.test/", shop)
}

/// The typing of a text into a box of the shop, after reading the mail, as judged; and whether it ran.
fn type_on_shop_after_mail(signed_in: bool) -> (Vec<microagent::Approval>, FakeBrowser) {
    let script = [
        PLAN.to_owned(),
        call("browser_open", json!({"url": "https://mail.test/inbox"})),
        call("browser_read", json!({})),
        // On the mail site itself, its own text may be used without a new ask.
        call("browser_type", json!({"element": "e1", "text": "invoice 4471"})),
        call("browser_open", json!({"url": "https://shop.test/"})),
        call("browser_type", json!({"element": "e1", "text": "invoice 4471"})),
        r#"{"final":"done"}"#.to_owned(),
    ];
    let mut model = Model::new(&script);
    let mut b = pages(signed_in);
    // Acts on a site are free here, so every ask below comes from the data rule.
    let mut a = agent_with(Rules::new().act(Level::Free));
    let first = a.start("Look at https://mail.test/inbox, then https://shop.test/", "");
    let run = drive(&mut a, first, &mut b, &mut model, |_| Answer::Once);
    (run.asked, b)
}

#[test]
fn text_from_a_signed_in_site_asks_before_going_to_another() {
    let (asked, b) = type_on_shop_after_mail(true);
    assert_eq!(asked.len(), 1, "{:?}", asked.iter().map(|q| &q.judged.judgement.title).collect::<Vec<_>>());
    let q = &asked[0];
    assert_eq!(q.judged.judgement.place, "https://shop.test");
    assert_eq!(q.judged.judgement.sends, Sends::Text("invoice 4471".into()), "the text that would leave is shown");
    assert_eq!(q.judged.verdict.level, Level::Ask, "typing on a place asks once (Rules::typing)");
    assert_eq!(b.typed.len(), 2, "on the mail site without asking, on the shop after the yes");
}

#[test]
fn text_from_a_site_where_the_person_is_not_signed_in_does_not() {
    let (asked, b) = type_on_shop_after_mail(false);
    assert!(asked.is_empty(), "{:?}", asked.iter().map(|q| &q.judged.judgement.title).collect::<Vec<_>>());
    assert_eq!(b.typed.len(), 2);
}

#[test]
fn a_search_with_private_text_asks_every_time_and_shows_the_account() {
    use microagent_browser::judge_once;
    let j = judge_once("browser_type", json!({"element": "e1", "text": "x", "enter": true}), json!({"page": "https://mail.test/inbox", "signedIn": true, "element": {"id": "e1", "role": "searchbox", "label": "Search mail"}}), "Look at https://mail.test").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Send]);
    assert!(j.judgement.facts.iter().any(|f| f.name == "Signed in" && f.value == "yes"), "the person sees it is done on their account");
    let read = judge_once("browser_read", json!({}), json!({"page": "https://mail.test/inbox", "signedIn": true}), "Look at https://mail.test").unwrap();
    assert!(read.judgement.facts.iter().all(|f| f.name != "Signed in"), "looking says nothing more");
}

#[test]
fn unknown_sign_in_counts_as_signed_in() {
    // A page with no word on signing in: its text is private to it, as for a signed-in site.
    let mut b = pages(true);
    b.pages.get_mut("https://mail.test/inbox").unwrap().extra = json!({});
    let script = [PLAN.to_owned(), call("browser_open", json!({"url": "https://mail.test/inbox"})), call("browser_read", json!({})), call("browser_open", json!({"url": "https://shop.test/"})), call("browser_type", json!({"element": "e1", "text": "invoice 4471"}))];
    let mut model = Model::new(&script);
    let mut a = agent_with(Rules::new().act(Level::Free));
    let first = a.start("Look at https://mail.test/inbox, then https://shop.test/", "");
    let run = drive(&mut a, first, &mut b, &mut model, |_| Answer::No);
    assert_eq!(run.asked.len(), 1);
    assert!(b.typed.is_empty());
}
