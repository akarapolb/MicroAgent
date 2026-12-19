//! 8.1: a run recorded, with secrets left out: a purchase in the fake shop.

mod common;

use common::{purchase, CARD};
use microagent_evals::Recording;

#[test]
fn a_purchase_is_recorded() {
    let (rec, world) = purchase();
    assert!(world.web.ordered, "the fake shop took the order");
    assert_eq!(rec.outcome["stop"], "done");
    let lines = rec.lines();
    let has = |words: &str| lines.iter().any(|l| l.contains(words));
    assert!(has("approve (lead) [act] \"Open https://shop.test/\""), "{lines:#?}");
    assert!(has("hand over (lead) \"Fill in \"Card number\"\""), "{lines:#?}");
    assert!(has("[buy] \"Click button \"Place order\"\" at https://shop.test {Button=Place order, Total=1,290.00 THB, Page=https://shop.test/checkout, Element=e8, Signed in=yes}"), "{lines:#?}");
    assert!(has("run (lead) browser_click {\"element\":\"e8\"} (every_time)"), "{lines:#?}");
    assert!(lines.last().unwrap().starts_with("done: done after"));
    // Every reply, fact and result is there to play again.
    for kind in ["ask", "plan", "inspect", "approve", "hand_over", "still_same", "run"] {
        assert!(rec.of(kind).count() > 0, "{kind}");
    }
}

#[test]
fn the_card_number_is_left_out() {
    let (rec, world) = purchase();
    let all = rec.to_json().to_string();
    for s in [CARD, "4111111111111111", "4111 1111"] {
        assert!(!all.contains(s), "{s} is in the recording");
    }
    assert!(rec.task.contains("•••"), "{}", rec.task);
    // The card was never typed by the agent: it was handed over.
    assert!(world.web.typed.is_empty());
    // And no time, which differs from run to run.
    assert!(!all.contains("\"ms\""));
}

#[test]
fn a_recording_is_saved_and_read_back() {
    let (rec, _) = purchase();
    let text = serde_json::to_string_pretty(&rec.to_json()).unwrap();
    let back = Recording::from_json(&serde_json::from_str(&text).unwrap()).unwrap();
    assert_eq!(back, rec);
    assert!(Recording::from_json(&serde_json::json!({"recording": 99})).is_err());
}

#[test]
fn the_same_run_records_the_same() {
    assert_eq!(purchase().0, purchase().0);
}
