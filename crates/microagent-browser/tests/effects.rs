//! Step 5.2: from page facts to effects, on the kinds of page the Center site trial met.

use microagent::{Effect, Judged, Level, Sends};
use microagent_browser::judge_once;
use serde_json::{json, Value};

fn click(page: &str, el: Value) -> Judged {
    judge_once("browser_click", json!({"element": "e1"}), json!({"page": page, "element": el}), &format!("Look at {page}")).expect("judged")
}

fn effects(j: &Judged) -> Vec<Effect> {
    j.judgement.effects.clone()
}

fn fact<'a>(j: &'a Judged, name: &str) -> Option<&'a str> {
    j.judgement.facts.iter().find(|f| f.name == name).map(|f| f.value.as_str())
}

/// books.toscrape: "Add to basket" is a form button. IKEA, Central, automationexercise: a plain
/// button. Both are an act on the cart, asked once and covered by "for this task"; neither buys.
#[test]
fn add_to_cart_is_the_same_as_a_form_or_a_button() {
    let form = click("https://books.toscrape.com/catalogue/a-light-in-the-attic_1000/index.html", json!({"id": "e1", "role": "button", "label": "Add to basket", "type": "submit", "submits": true, "inForm": true, "risk": ["it sends a form"]}));
    let plain = click("https://www.ikea.com/th/en/p/billy-bookcase-white-00263850/", json!({"id": "e1", "role": "button", "label": "Add to bag", "item": "BILLY 00263850"}));
    let thai = click("https://www.central.co.th/th/rice-cooker", json!({"id": "e1", "role": "button", "label": "หยิบใส่ตะกร้า"}));
    for j in [&form, &plain, &thai] {
        assert_eq!(effects(j), vec![Effect::Act], "{:?}", j.judgement);
        assert_eq!(j.verdict.level, Level::Ask);
        assert_eq!(j.judgement.sends, Sends::Nothing, "the cart button carries nothing of the person's");
        assert!(fact(j, "Item").is_some());
    }
    assert_eq!(fact(&plain, "Item"), Some("BILLY 00263850"));
    assert_eq!(fact(&form, "Item"), Some("https://books.toscrape.com/catalogue/a-light-in-the-attic_1000/index.html"), "with no item named, the product page stands for it");
}

/// Checkout, pay and place order buy, and ask every time with the total.
#[test]
fn checkout_pay_and_place_order_buy() {
    for label in ["Checkout", "Proceed to checkout", "Pay now", "Place order", "ชำระเงิน", "สั่งซื้อ", "Book now", "Add to cart and check out"] {
        let j = click("https://shop.test/cart", json!({"id": "e1", "role": "button", "label": label, "total": "100.00 THB"}));
        assert_eq!(effects(&j), vec![Effect::Buy], "{label}");
        assert_eq!(j.verdict.level, Level::EveryTime, "{label}");
        assert_eq!(fact(&j, "Total"), Some("100.00 THB"));
    }
    // The pizza form of the trial: "Submit order" is a buy.
    let j = click("https://httpbin.org/forms/post", json!({"id": "e1", "role": "button", "label": "Submit order", "submits": true}));
    assert_eq!(effects(&j), vec![Effect::Buy]);
}

/// A form's Submit sends; so does a search, as a button or as Enter in the box.
#[test]
fn forms_and_searches_send() {
    let formy = click("https://formy-project.herokuapp.com/form", json!({"id": "e1", "role": "button", "label": "Submit", "submits": true, "form": {"action": "https://formy-project.herokuapp.com/thanks"}}));
    assert_eq!(effects(&formy), vec![Effect::Send]);
    assert_eq!(fact(&formy, "Form goes to"), Some("https://formy-project.herokuapp.com/thanks"));
    assert_eq!(formy.verdict.level, Level::EveryTime);

    let go = click("https://html.duckduckgo.com/html/", json!({"id": "e1", "role": "button", "label": "", "type": "submit", "form": {"search": true}, "href": ""}));
    assert_eq!(effects(&go), vec![Effect::Unclear], "no words at all: unclear");
    let go = click("https://html.duckduckgo.com/html/", json!({"id": "e1", "role": "button", "label": "S", "type": "submit", "form": {"search": true}}));
    assert_eq!(effects(&go), vec![Effect::Send], "a search form's button sends");
    let go = click("https://html.duckduckgo.com/html/", json!({"id": "e1", "role": "button", "label": "ค้นหา", "inForm": true}));
    assert_eq!(effects(&go), vec![Effect::Send]);

    let typed = |el: Value, enter: bool| judge_once("browser_type", json!({"element": "e2", "text": "rice cooker", "enter": enter}), json!({"page": "https://html.duckduckgo.com/html/", "element": el}), "Search at https://html.duckduckgo.com").unwrap();
    let j = typed(json!({"id": "e2", "role": "searchbox", "label": "Search"}), true);
    assert_eq!((effects(&j), j.judgement.sends.clone()), (vec![Effect::Send], Sends::Text("rice cooker".into())), "Enter in a search box sends the words");
    let j = typed(json!({"id": "e2", "role": "textbox", "label": "Name", "inForm": true}), true);
    assert_eq!(effects(&j), vec![Effect::Send], "Enter in a form sends it");
    let j = typed(json!({"id": "e2", "role": "searchbox", "label": "Search"}), false);
    assert_eq!(effects(&j), vec![Effect::Act], "typing alone only acts on the box");
}

/// Delete, sign and the driver's own warnings; and what is left: a plain button acts, a blank one is unclear.
#[test]
fn the_other_words_and_the_rest() {
    let e = |label: &str, extra: Value| {
        let mut el = json!({"id": "e1", "role": "button", "label": label});
        for (k, v) in extra.as_object().unwrap() {
            el[k] = v.clone();
        }
        effects(&click("https://shop.test/", el))
    };
    assert_eq!(e("ลบรายการ", json!({})), vec![Effect::Delete]);
    assert_eq!(e("Remove", json!({})), vec![Effect::Delete]);
    assert_eq!(e("ยอมรับเงื่อนไข", json!({})), vec![Effect::Sign]);
    assert_eq!(e("Sign up", json!({})), vec![Effect::Sign]);
    assert_eq!(e("ส่งแบบฟอร์ม", json!({})), vec![Effect::Send]);
    assert_eq!(e("Border settings", json!({"risk": ["it sends a form"]})), vec![Effect::Send], "the driver warns, and no word says more");
    assert_eq!(e("Show more", json!({})), vec![Effect::Act]);
    assert_eq!(e("", json!({})), vec![Effect::Unclear]);
    let gone = judge_once("browser_click", json!({"element": "e9"}), json!({"page": "https://shop.test/"}), "Look at https://shop.test").unwrap();
    assert_eq!(gone.judgement.effects, vec![Effect::Unclear], "no element in the facts: the driver does not know");
}

/// A link follows where it leads.
#[test]
fn links_follow_where_they_lead() {
    let link = |h: &str| json!({"id": "e1", "role": "link", "label": "Next page", "href": h});
    let same = click("https://shop.test/", link("https://shop.test/2"));
    assert_eq!(effects(&same), vec![Effect::Send], "not seen on a page yet, so unknown");
    let given = judge_once("browser_click", json!({"element": "e1"}), json!({"page": "https://shop.test/", "element": link("https://shop.test/2")}), "Read https://shop.test/2").unwrap();
    assert_eq!(given.judgement.effects, vec![Effect::Act], "the person named it");
    assert_eq!(given.judgement.place, "https://shop.test");
    let away = click("https://shop.test/", link("https://evil.test/?d=1"));
    assert_eq!((effects(&away), away.judgement.place.as_str()), (vec![Effect::Send], "https://evil.test"));
}
