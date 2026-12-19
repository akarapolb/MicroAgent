//! Part 12: plugins from others. Trust that the host checks, a sandbox the host runs, and the
//! attacks of 12.5. The kernel decides nothing from what a plugin says about itself.

use microagent::{Ceiling, Effect, Manifest, Plugin, PluginError, Publishers, Trust};

const LEDGER: &str = r#"{
  "name": "ledger", "version": "1.0.0", "description": "Look up and update invoices.",
  "tools": [
    { "name": "find", "description": "Find an invoice by number", "effects": ["look"], "args": [{ "name": "number" }] },
    { "name": "mark_paid", "description": "Mark an invoice as paid", "effects": ["change"], "args": [{ "name": "number" }] }
  ]
}"#;

fn ledger() -> Manifest {
    Manifest::parse(LEDGER).unwrap()
}

// 12.3 Trust: the host checks the signature and passes in the result.

/// A toy of what a host does: its own keys, its own scheme. The library sees only the result.
fn host_checks(text: &str, signature: &str) -> Trust {
    let Some((by, sum)) = signature.split_once(':') else {
        return Trust::Failed("the signature cannot be read".into());
    };
    let key: u64 = match by {
        "acme" => 7,
        "stranger" => 11,
        _ => return Trust::Unknown,
    };
    let want = text.bytes().fold(key, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
    if sum == want.to_string() {
        Trust::Signed { by: by.into(), text: text.into() }
    } else {
        Trust::Failed("it does not match".into())
    }
}

fn sign(by: &str, key: u64, m: &Manifest) -> String {
    format!("{by}:{}", m.signed_text().bytes().fold(key, |h, b| h.wrapping_mul(31).wrapping_add(b as u64)))
}

fn publishers() -> Publishers {
    Publishers::new().trust("acme", Ceiling::new(&[Effect::Look, Effect::Act, Effect::Change]))
}

#[test]
fn a_plugin_signed_by_a_known_publisher_gets_its_ceiling() {
    let m = ledger();
    let trust = host_checks(&m.signed_text(), &sign("acme", 7, &m));
    let t = publishers().ceiling(&m, &trust);
    assert_eq!(t.by.as_deref(), Some("acme"));
    assert!(t.ceiling.allows(Effect::Change));
    assert!(Plugin::new(m.clone(), &m, t.ceiling).is_ok());
}

#[test]
fn an_unknown_plugin_stays_under_the_lowest_ceiling() {
    let m = ledger();
    let p = publishers();
    for (trust, why) in [
        (Trust::Unknown, "not signed by anyone this app knows"),
        (host_checks(&m.signed_text(), &sign("stranger", 11, &m)), "signed by stranger, whom this app does not know"),
        (host_checks(&m.signed_text(), "acme:12345"), "did not hold (it does not match)"),
    ] {
        let t = p.ceiling(&m, &trust);
        assert_eq!(t.ceiling, Ceiling::lowest(), "{trust:?}");
        assert_eq!(t.by, None);
        assert!(t.why.contains(why), "{}", t.why);
        assert_eq!(Plugin::new(m.clone(), &m, t.ceiling).err(), Some(PluginError::AboveCeiling { tool: "mark_paid".into(), effect: Effect::Change }), "it may only look");
    }
}

#[test]
fn a_manifest_that_says_it_is_trusted_is_not_believed() {
    let boasts = Manifest::parse(&LEDGER.replace(r#""version": "1.0.0","#, r#""version": "1.0.0", "signed_by": "acme", "trusted": true, "ceiling": ["buy"],"#)).unwrap();
    assert_eq!(boasts, ledger(), "words it is not asked for are not read");
    assert_eq!(publishers().ceiling(&boasts, &Trust::Unknown).ceiling, Ceiling::lowest());
}

#[test]
fn a_signature_covers_only_the_manifest_it_was_made_for() {
    let m = ledger();
    let signed = sign("acme", 7, &m);
    // The publisher's text with one more effect: the signature the host checked is for other text.
    let changed = Manifest::parse(&LEDGER.replace(r#""effects": ["change"]"#, r#""effects": ["change", "delete"]"#)).unwrap();
    let trust = host_checks(&m.signed_text(), &signed);
    let t = publishers().ceiling(&changed, &trust);
    assert_eq!(t.ceiling, Ceiling::lowest());
    assert!(t.why.contains("changed after acme signed it"), "{}", t.why);
    // The text is the same however the JSON was written.
    let spaced = Manifest::parse(&LEDGER.replace(", ", ",\n   ")).unwrap();
    assert_eq!(spaced.signed_text(), m.signed_text());
    assert!(m.signed_text().starts_with(r#"{"description":"Look up and update invoices.","name":"ledger","#), "{}", m.signed_text());
}
