//! Step 14.1: every tool, run through the gate on a fake screen.

mod fake;

use fake::{agent, call, ctl, drive, win, Does, FakeScreen, Model, PLAN};
use microagent::{Answer, Effect};
use microagent_computer::{Computer, LOOKS, TOOLS};
use serde_json::json;

pub fn notepad() -> FakeScreen {
    FakeScreen::new()
        .with(
            "notepad",
            win(
                "notes.txt - Notepad",
                vec![
                    ctl("c1", json!({"name": "Text editor", "role": "document"}), (0, 40, 800, 600), Does::Nothing),
                    ctl("c2", json!({"name": "Edit", "role": "menuitem"}), (40, 0, 80, 20), Does::Nothing),
                ],
            ),
        )
        .focus("notepad", "c1")
}

#[test]
fn a_fake_screen_runs_every_tool() {
    let script = [
        PLAN.to_owned(),
        call("computer_apps", json!({})),
        call("computer_open_app", json!({"app": "notepad"})),
        call("computer_screenshot", json!({"app": "notepad"})),
        call("computer_click", json!({"app": "notepad", "x": 100, "y": 100, "label": "text"})),
        call("computer_click_control", json!({"app": "notepad", "control": "Edit"})),
        call("computer_steps", json!({"app": "notepad", "steps": [{"do": "click_control", "control": "Text editor"}, {"do": "type", "text": "hi"}]})),
        call("computer_double_click", json!({"app": "notepad", "x": 100, "y": 100})),
        call("computer_right_click", json!({"app": "notepad", "x": 100, "y": 100})),
        call("computer_move", json!({"app": "notepad", "x": 10, "y": 10})),
        call("computer_type", json!({"app": "notepad", "text": "Dana"})),
        call("computer_key", json!({"app": "notepad", "key": "Tab"})),
        call("computer_scroll", json!({"app": "notepad", "x": 100, "y": 100, "direction": "down"})),
        call("computer_wait", json!({"seconds": 1})),
        r#"{"final":"done"}"#.to_owned(),
    ];
    let mut model = Model::new(&script);
    let mut s = notepad();
    let mut a = agent();
    a.set_max_calls(20);
    let run = drive(&mut a, "Write in notepad", &mut s, &mut model, |_| Answer::Task);
    let mut ran = s.ran.clone();
    ran.sort();
    ran.dedup();
    let mut all = TOOLS.to_vec();
    all.sort();
    assert_eq!(ran, all, "every tool ran");
    assert_eq!(s.inspected.len(), TOOLS.len(), "each call was judged on the window as it was");
    assert_eq!(s.typed, vec![("c1".to_string(), "hi".to_string()), ("c1".to_string(), "Dana".to_string())]);
    // Looking never asks.
    assert!(run.asked.iter().all(|q| !LOOKS.contains(&q.judged.tool.as_str())), "{:?}", run.titles());
    // Opening the app is an act on it, and the place of every call is the app.
    let first = &run.asked[0].judged;
    assert_eq!((first.tool.as_str(), first.judgement.effects.clone(), first.judgement.place.as_str()), ("computer_open_app", vec![Effect::Act], "notepad"));
    assert!(run.asked.iter().all(|q| q.judged.judgement.place == "notepad"));
}

#[test]
fn what_an_app_shows_is_private_to_it_and_pictures_are_not_saved() {
    let mut model = Model::new(&[PLAN.to_owned(), call("computer_screenshot", json!({"app": "notepad"}))]);
    let mut s = notepad();
    let mut a = agent();
    let run = drive(&mut a, "Look at notepad", &mut s, &mut model, |_| Answer::Once);
    assert!(run.asked.is_empty(), "a picture only looks");
    assert_eq!(s.shots, 1);
    let saved = a.snapshot();
    assert!(!saved.contains("PIXELS-OF-notepad"), "the picture's data is never in a snapshot");
    assert!(saved.contains(r#""app":"notepad""#), "the computer keeps the app it is in: {saved}");
    assert!(saved.contains("notepad"), "the text is marked private to the app");
}

#[test]
fn the_name_is_taken_once() {
    use microagent::{Agent, Config, Rules};
    let twice = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(Computer::new()), Box::new(Computer::new())], Rules::default(), vec![]);
    assert!(twice.is_err());
    // Beside the browser, it is its own extension.
    let both = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(Computer::new()), Box::new(microagent_browser::Browser::new())], Rules::default(), vec![]);
    assert!(both.is_ok());
}

#[test]
fn pictures_from_a_batch_are_not_saved_either() {
    let two = r#"{"tools":[{"tool":"computer_screenshot","args":{"app":"notepad"}},{"tool":"computer_screenshot","args":{"app":"notepad"}}]}"#;
    let mut model = Model::new(&[PLAN.to_owned(), two.to_owned()]);
    let mut s = notepad();
    use microagent::{Agent, Config, Rules};
    let mut a = Agent::new(Config { max_batch: 4, ..Config::default() }, vec![]).with_extensions(vec![Box::new(Computer::new())], Rules::default(), vec![]).unwrap();
    let run = drive(&mut a, "Look at notepad twice", &mut s, &mut model, |_| Answer::Once);
    assert_eq!(s.shots, 2, "{:?}", run.prompts.last());
    let saved = a.snapshot();
    assert!(!saved.contains("PIXELS-OF-notepad"), "{saved}");
}
