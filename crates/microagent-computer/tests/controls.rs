//! Step 14.2: facts from the app's own controls where they can be read, otherwise unclear.

mod fake;

use fake::{agent, call, ctl, drive, win, Does, FakeScreen, Model, PLAN};
use microagent::{Answer, Effect, Level, Sends};
use microagent_computer::judge_once;
use serde_json::{json, Value};

fn word() -> Value {
    json!({"app": "winword", "window": "report.docx - Word"})
}

fn with(mut f: Value, k: &str, v: Value) -> Value {
    f[k] = v;
    f
}

fn effects(tool: &str, args: Value, facts: Value) -> (Vec<Effect>, Level) {
    let j = judge_once(tool, args, facts, "Edit report.docx").expect("judged");
    (j.judgement.effects, j.verdict.level)
}

#[test]
fn a_named_control_is_judged_by_its_name_and_role() {
    let bold = with(word(), "control", json!({"name": "Bold", "role": "button"}));
    let j = judge_once("computer_click_control", json!({"app": "winword", "control": "Bold"}), bold, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Act]);
    assert_eq!(j.judgement.place, "winword", "the place is the app");
    assert_eq!(j.judgement.title, "Click button \"Bold\"");
    let names: Vec<&str> = j.judgement.facts.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["Window", "Control", "Role"]);
    assert_eq!(j.verdict.level, Level::Ask, "the first act in an app asks, as a site does");

    let share = with(word(), "control", json!({"name": "Share", "role": "button"}));
    assert_eq!(effects("computer_click_control", json!({"app": "winword", "control": "Share"}), share), (vec![Effect::Send], Level::EveryTime));
    let thai = with(word(), "control", json!({"name": "ลบ", "role": "button"}));
    assert_eq!(effects("computer_click_control", json!({"app": "winword", "control": "ลบ"}), thai).0, vec![Effect::Delete]);
}

#[test]
fn a_bare_point_asks() {
    let args = json!({"app": "winword", "x": 300, "y": 200, "label": "the text"});
    let j = judge_once("computer_click", args, with(word(), "point", json!({"x": 300, "y": 200})), "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Unclear]);
    assert_eq!(j.verdict.level, Level::Ask);
    assert!(j.judgement.facts.iter().any(|f| f.name == "Point" && f.value == "300, 200"));
    assert!(j.judgement.facts.iter().any(|f| f.name == "The model says" && f.value == "the text"), "the model's word is shown");
    // The model's word can make it stricter, never milder.
    let send = judge_once("computer_click", json!({"app": "winword", "x": 300, "y": 200, "label": "Send"}), word(), "").unwrap();
    assert_eq!(send.judgement.effects, vec![Effect::Unclear, Effect::Send]);
    assert_eq!(send.verdict.level, Level::EveryTime);
    let named = with(word(), "control", json!({"name": "Share", "role": "button"}));
    let calm = judge_once("computer_click", json!({"app": "winword", "x": 1, "y": 1, "label": "Bold"}), named, "").unwrap();
    assert_eq!(calm.judgement.effects, vec![Effect::Send], "a calm label does not make Share milder");
    // Under the point, a control the app names is judged by its name.
    let under = with(word(), "control", json!({"name": "Bold", "role": "button"}));
    assert_eq!(effects("computer_click", json!({"app": "winword", "x": 1, "y": 1}), under).0, vec![Effect::Act]);
    // Only pointing is an act, wherever it is.
    assert_eq!(effects("computer_move", json!({"app": "winword", "x": 1, "y": 1}), word()).0, vec![Effect::Act]);
}

#[test]
fn what_cannot_be_read_is_unclear() {
    let missing = judge_once("computer_click_control", json!({"app": "winword", "control": "Send now"}), word(), "").unwrap();
    assert_eq!(missing.judgement.effects, vec![Effect::Unclear], "no control by that name now");
    let nameless = with(word(), "control", json!({"role": "button"}));
    assert_eq!(effects("computer_click_control", json!({"app": "winword", "control": "x"}), nameless).0, vec![Effect::Unclear]);
    let typed = judge_once("computer_type", json!({"app": "winword", "text": "hello"}), word(), "").unwrap();
    assert_eq!(typed.judgement.effects, vec![Effect::Unclear], "nobody can say where the keys go");
    assert_eq!(typed.judgement.sends, Sends::Text("hello".into()));
}

#[test]
fn files_that_run_links_and_the_drivers_warnings() {
    let explorer = json!({"app": "explorer", "window": "Downloads"});
    let setup = with(explorer.clone(), "control", json!({"name": "setup.exe", "role": "listitem", "path": "C:\\Users\\p\\Downloads\\setup.exe"}));
    let j = judge_once("computer_double_click", json!({"app": "explorer", "x": 5, "y": 5}), setup, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Unclear]);
    assert!(j.judgement.facts.iter().any(|f| f.name == "Runs"));
    let doc = with(explorer, "control", json!({"name": "notes.docx", "role": "listitem", "path": "C:\\t\\notes.docx"}));
    assert_eq!(effects("computer_double_click", json!({"app": "explorer", "x": 5, "y": 5}), doc).0, vec![Effect::Act], "opening a document");
    let link = with(word(), "control", json!({"name": "our site", "role": "hyperlink", "value": "https://example.test/?q=1"}));
    let j = judge_once("computer_click_control", json!({"app": "winword", "control": "our site"}), link, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Send], "a link leaves the app for the web");
    assert_eq!(j.judgement.sends, Sends::Text("https://example.test/?q=1".into()));
    let warned = with(word(), "control", json!({"name": "Sync", "role": "button", "risk": ["uploads the document"]}));
    assert_eq!(effects("computer_click_control", json!({"app": "winword", "control": "Sync"}), warned).0, vec![Effect::Send]);
    let off = with(word(), "control", json!({"name": "Share", "role": "button", "enabled": false}));
    assert_eq!(effects("computer_click_control", json!({"app": "winword", "control": "Share"}), off).0, vec![Effect::Act], "a control that cannot be used does nothing");
}

#[test]
fn typing_keys_and_steps() {
    let body = with(word(), "control", json!({"name": "Page 1 content", "role": "document"}));
    let j = judge_once("computer_type", json!({"app": "winword", "text": "Hello"}), body.clone(), "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Act]);
    assert_eq!(j.judgement.sends, Sends::Text("Hello".into()));
    assert_eq!(effects("computer_key", json!({"app": "winword", "key": "tab"}), body.clone()).0, vec![Effect::Act]);
    assert_eq!(effects("computer_key", json!({"app": "winword", "key": "ctrl+enter"}), body).0, vec![Effect::Unclear], "a key whose meaning depends on the app");
    let steps = json!({"app": "winword", "steps": [{"do": "click_control", "control": "Bold"}, {"do": "type", "text": "Title"}, {"do": "wait", "seconds": 1}]});
    let mut facts = word();
    facts["steps"] = json!([{"control": {"name": "Bold", "role": "button"}}, {"control": {"name": "Page 1 content", "role": "document"}}, {}]);
    let j = judge_once("computer_steps", steps, facts, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Act, Effect::Look]);
    assert_eq!(j.judgement.title, "Do 3 steps in winword");
    assert!(j.judgement.facts.iter().any(|f| f.name == "Step 1" && f.value == "Click button \"Bold\""));
    assert!(j.judgement.facts.iter().any(|f| f.name == "2. Text" && f.value == "Title"));
    assert_eq!(j.judgement.sends, Sends::Text("Title".into()));
    // One step that sends makes the whole call a send.
    let mut facts = word();
    facts["steps"] = json!([{"control": {"name": "Bold", "role": "button"}}, {"control": {"name": "Share", "role": "button"}}]);
    let j = judge_once("computer_steps", json!({"app": "winword", "steps": [{"do": "click_control", "control": "Bold"}, {"do": "click_control", "control": "Share"}]}), facts, "").unwrap();
    assert_eq!(j.judgement.effects, vec![Effect::Act, Effect::Send]);
    assert_eq!(j.verdict.level, Level::EveryTime);
}

#[test]
fn a_yes_for_unclear_points_covers_them_in_that_app_only() {
    let screen = FakeScreen::new()
        .with("winword", win("report.docx - Word", vec![ctl("c1", json!({"name": "Share", "role": "button"}), (0, 0, 50, 20), Does::Send)]))
        .with("excel", win("Book1 - Excel", vec![]));
    let click = |app: &str, x: i64| call("computer_click", json!({"app": app, "x": x, "y": 300}));
    let script = [PLAN.to_owned(), click("winword", 100), click("winword", 200), click("excel", 100), click("winword", 10).replace("300", "10"), r#"{"final":"ok"}"#.to_owned()];
    let mut s = screen;
    let mut a = agent();
    let run = drive(&mut a, "Click around", &mut s, &mut Model::new(&script), |_| Answer::Task);
    let titles = run.titles();
    assert_eq!(titles, vec!["Click at 100, 300", "Click at 100, 300", "Click button \"Share\""], "the second point in Word runs on the yes; Excel asks; Share asks");
    assert_eq!(run.asked[1].judged.judgement.place, "excel");
    assert_eq!(s.sent, 1);
}
