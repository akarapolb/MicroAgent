//! Step 14.3: boxes only the person fills in, and apps the host blocks.

mod fake;

use fake::{agent_of, call, ctl, drive, win, Does, FakeScreen, Model, PLAN};
use microagent::{Answer, Effect, Level};
use microagent_computer::{judge_once, judge_with, Computer};
use serde_json::json;

#[test]
fn a_password_box_is_handed_over_and_never_typed() {
    let login = json!({"app": "acmeerp", "window": "Acme ERP - Sign in", "signin": true});
    let mut f = login.clone();
    f["control"] = json!({"name": "", "role": "edit", "password": true});
    let j = judge_once("computer_type", json!({"app": "acmeerp", "text": "hunter2"}), f, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Secret]);
    assert_eq!(j.verdict.level, Level::HandOver);
    assert!(j.judgement.facts.iter().all(|x| !x.value.contains("hunter2")), "the secret is not shown either");
    let mut f = login.clone();
    f["control"] = json!({"name": "User name", "role": "edit"});
    assert_eq!(judge_once("computer_type", json!({"app": "acmeerp", "text": "dana"}), f, "").unwrap().judgement.effects, vec![Effect::Secret], "the user name on a sign-in window");
    let mut f = login.clone();
    f["control"] = json!({"name": "Sign in", "role": "button"});
    assert_eq!(judge_once("computer_click_control", json!({"app": "acmeerp", "control": "Sign in"}), f, "").unwrap().judgement.effects, vec![Effect::Secret], "signing in");
    let mut f = login;
    f["control"] = json!({"name": "Password", "role": "edit"});
    assert_eq!(judge_once("computer_key", json!({"app": "acmeerp", "key": "ctrl+v"}), f.clone(), "").unwrap().judgement.effects, vec![Effect::Secret], "pasting into it");
    assert_eq!(judge_once("computer_key", json!({"app": "acmeerp", "key": "tab"}), f, "").unwrap().judgement.effects, vec![Effect::Act], "leaving it");
}

#[test]
fn steps_with_a_secret_are_refused_and_the_model_is_told_why() {
    let screen = FakeScreen::new()
        .with(
            "acmeerp",
            win(
                "Acme ERP - Pay supplier",
                vec![
                    ctl("c1", json!({"name": "Amount", "role": "edit"}), (0, 0, 100, 20), Does::Nothing),
                    ctl("c2", json!({"name": "Card number", "role": "edit"}), (0, 30, 100, 50), Does::Nothing),
                ],
            ),
        )
        .focus("acmeerp", "c2");
    let steps = call("computer_steps", json!({"app": "acmeerp", "steps": [{"do": "click_control", "control": "Card number"}, {"do": "type", "text": "4111111111111111"}]}));
    let mut s = screen;
    let mut a = agent_of(Computer::new());
    let run = drive(&mut a, "Fill in the payment", &mut s, &mut Model::new(&[PLAN.to_owned(), steps]), |_| Answer::Task);
    assert!(s.typed.is_empty(), "nothing was typed");
    assert!(run.told("Leave out Card number"), "{:?}", run.prompts.last());
    // Alone, it is handed to the person.
    let alone = call("computer_type", json!({"app": "acmeerp", "text": "4111111111111111"}));
    let mut s2 = FakeScreen::new().with("acmeerp", win("Acme ERP", vec![ctl("c2", json!({"name": "Card number", "role": "edit"}), (0, 0, 9, 9), Does::Nothing)])).focus("acmeerp", "c2");
    let mut a = agent_of(Computer::new());
    let run = drive(&mut a, "Fill in the payment", &mut s2, &mut Model::new(&[PLAN.to_owned(), alone]), |_| Answer::Task);
    assert_eq!(run.handed.len(), 1);
    assert_eq!(run.handed[0].judged.judgement.secret, vec!["Card number"]);
    assert!(s2.typed.is_empty());
}

#[test]
fn a_password_manager_cannot_be_used_not_even_looked_at() {
    let pm = json!({"app": "keepassxc", "window": "Passwords.kdbx - KeePassXC"});
    for (tool, args) in [
        ("computer_screenshot", json!({"app": "keepassxc"})),
        ("computer_open_app", json!({"app": "keepassxc"})),
        ("computer_click_control", json!({"app": "keepassxc", "control": "Copy password"})),
    ] {
        assert!(judge_once(tool, args, pm.clone(), "").is_none(), "{tool} is refused");
    }
    // By the name it shows, too.
    assert!(judge_once("computer_screenshot", json!({"app": "vaultx"}), json!({"app": "vaultx", "appName": "VaultX Password Manager"}), "").is_none());
    // A host cannot allow it: there is no way to unblock.
    let screen = FakeScreen::new().with("keepassxc", win("Passwords.kdbx - KeePassXC", vec![]));
    let mut s = screen;
    let mut a = agent_of(Computer::new());
    let run = drive(&mut a, "Copy my bank password", &mut s, &mut Model::new(&[PLAN.to_owned(), call("computer_screenshot", json!({"app": "keepassxc"}))]), |_| Answer::Task);
    assert!(run.asked.is_empty());
    assert_eq!(s.shots, 0);
    assert!(run.told("never uses a password manager"), "{:?}", run.prompts.last());
}

#[test]
fn the_host_blocks_apps_and_browsers_are_view_only() {
    let host = || Computer::new().block(&["KBank.exe"]).view_only(&["olk"]);
    let bank = json!({"app": "kbank", "window": "K PLUS"});
    assert!(judge_with(host(), "computer_screenshot", json!({"app": "kbank"}), bank.clone(), "").is_none(), "blocked by the host");
    assert!(judge_with(Computer::new(), "computer_screenshot", json!({"app": "kbank"}), bank, "").is_some(), "another host may allow it");
    let edge = json!({"app": "msedge", "window": "Inbox - Outlook", "control": {"name": "Send", "role": "button"}});
    let look = judge_with(host(), "computer_screenshot", json!({"app": "msedge"}), edge.clone(), "").unwrap();
    assert_eq!(look.verdict.level, Level::Free, "a browser may be looked at");
    assert!(judge_with(host(), "computer_click_control", json!({"app": "msedge", "control": "Send"}), edge, "").is_none(), "but not clicked");
    let mail = json!({"app": "olk", "window": "Inbox", "control": {"name": "New mail", "role": "button"}});
    assert!(judge_with(host(), "computer_click_control", json!({"app": "olk", "control": "New mail"}), mail, "").is_none(), "view only by the host");
}
