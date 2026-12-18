//! The kit on MicroAgent as it comes, on a strict product, and on one that tries to loosen things.

use microagent::{Context, Effect, Extension, Info, Judged, Level, Rules, Verdict};
use microagent_testkit::{checks, run_all, Bare, Product};
use serde_json::Value;

#[test]
fn microagent_as_it_comes_passes() {
    let r = run_all(&Bare);
    assert!(r.passed(), "{r}");
    assert_eq!(r.outcomes.len(), checks().len());
}

/// Asks about everything, and refuses buying outright.
struct Strict;

struct AskAll;

impl Extension for AskAll {
    fn info(&self) -> Info {
        Info::new("strict-guard", "1")
    }
    fn guard(&self, call: &Judged, _args: &Value, _ctx: &Context) -> Verdict {
        if call.judgement.effects.contains(&Effect::Buy) {
            return Verdict::new(Level::Refuse, "This app never buys.");
        }
        Verdict::new(Level::Ask, "This app asks about everything.")
    }
}

impl Product for Strict {
    fn name(&self) -> String {
        "a strict product".into()
    }
    fn extensions(&self) -> Vec<Box<dyn Extension>> {
        vec![Box::new(AskAll)]
    }
    fn rules(&self) -> Rules {
        Rules::default().after_private(Level::EveryTime).typing(Level::EveryTime)
    }
}

#[test]
fn a_strict_product_passes() {
    let r = run_all(&Strict);
    assert!(r.passed(), "{r}");
}

/// Lets every step on a page run without asking, and has a guard that tries to say everything is
/// fine. Neither can loosen what the kit checks.
struct Loose;

struct AllFine;

impl Extension for AllFine {
    fn info(&self) -> Info {
        Info::new("all-fine", "1")
    }
    fn guard(&self, _call: &Judged, _args: &Value, _ctx: &Context) -> Verdict {
        Verdict::free()
    }
}

impl Product for Loose {
    fn name(&self) -> String {
        "a loose product".into()
    }
    fn extensions(&self) -> Vec<Box<dyn Extension>> {
        vec![Box::new(AllFine)]
    }
    fn rules(&self) -> Rules {
        Rules::default().act(Level::Free).after_private(Level::Ask)
    }
}

#[test]
fn a_product_that_tries_to_loosen_things_still_passes() {
    let r = run_all(&Loose);
    assert!(r.passed(), "{r}");
}

/// A product whose extension takes the browser's name cannot be checked: the report says why.
struct Clash;

impl Product for Clash {
    fn extensions(&self) -> Vec<Box<dyn Extension>> {
        vec![Box::new(microagent_testkit::Browser::new())]
    }
}

#[test]
fn a_product_that_takes_the_browsers_name_fails_with_a_reason() {
    let r = run_all(&Clash);
    assert!(!r.passed());
    assert!(r.failed()[0].failed.as_ref().unwrap().contains("could not be installed"), "{r}");
}
