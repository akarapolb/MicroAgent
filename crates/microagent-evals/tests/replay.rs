//! 8.2: a recording played again without a model. The same agent does the same; a changed rule
//! shows up as a difference.

mod common;

use common::{agent, agent_with, purchase};
use microagent::{Context, Extension, Info, Judged, Level, Rules, Verdict};
use microagent_evals::{diff, replay, Recording};
use serde_json::Value;

#[test]
fn the_same_agent_does_the_same() {
    let (rec, _) = purchase();
    let again = replay(&rec, &mut agent());
    assert!(again.same(), "{:#?}", again.differences);
    assert!(again.misses.is_empty(), "{:#?}", again.misses);
    assert_eq!(again.recording.lines(), rec.lines());
    assert_eq!(again.recording.spans, rec.spans);
}

#[test]
fn a_saved_recording_plays_the_same() {
    let (rec, _) = purchase();
    let back = Recording::from_json(&serde_json::from_str(&rec.to_json().to_string()).unwrap()).unwrap();
    assert!(replay(&back, &mut agent()).same());
}

#[test]
fn a_milder_rule_shows_up_as_a_difference() {
    // Acting on a site no longer asks: the question for the shop is gone, and the calls it covered
    // run as free. The rest (the checkout, the order, the card) is the same.
    let (rec, _) = purchase();
    let again = replay(&rec, &mut agent_with(Rules::new().act(Level::Free), vec![]));
    let d = &again.differences;
    assert!(d[0].starts_with("- approve (lead) [act] \"Open https://shop.test/\""), "{d:#?}");
    for pair in d[1..].chunks(2) {
        assert!(pair[0].starts_with("- run (lead) ") && pair[0].ends_with(" (ask)"), "{d:#?}");
        assert_eq!(pair[1], pair[0].replacen("- ", "+ ", 1).replace(" (ask)", " (free)"), "{d:#?}");
    }
    assert!(d.len() >= 3, "{d:#?}");
    assert!(!d.iter().any(|l| l.contains("[buy]") || l.contains("hand over")), "{d:#?}");
}

/// A guard that refuses every purchase.
struct NoBuying;

impl Extension for NoBuying {
    fn info(&self) -> Info {
        Info::new("no-buying", "0.1.0")
    }
    fn guard(&self, call: &Judged, _: &Value, _: &Context) -> Verdict {
        if call.judgement.effects.contains(&microagent::Effect::Buy) {
            Verdict::new(Level::Refuse, "this app does not buy anything")
        } else {
            Verdict::free()
        }
    }
}

#[test]
fn a_stricter_rule_shows_up_as_a_difference() {
    let (rec, _) = purchase();
    let again = replay(&rec, &mut agent_with(Rules::default(), vec![Box::new(NoBuying)]));
    let d = again.differences.join("\n");
    // The checkout and the order are no longer asked about, and the order is never placed.
    assert!(d.contains("- approve (lead) [buy] \"Click link \"Proceed to checkout\"\""), "{d}");
    assert!(d.contains("- approve (lead) [buy] \"Click button \"Place order\"\""), "{d}");
    assert!(d.contains("- run (lead) browser_click {\"element\":\"e8\"} (every_time)"), "{d}");
    assert!(!again.recording.lines().iter().any(|l| l.starts_with("run (lead) browser_click {\"element\":\"e8\"}")));
}

#[test]
fn lines_only_one_side_has() {
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert!(diff(&v(&["a", "b", "c"]), &v(&["a", "b", "c"])).is_empty());
    assert_eq!(diff(&v(&["a", "b", "c"]), &v(&["a", "x", "c"])), ["- b", "+ x"]);
    assert_eq!(diff(&v(&["a", "c"]), &v(&["a", "b", "c", "d"])), ["+ b", "+ d"]);
}
