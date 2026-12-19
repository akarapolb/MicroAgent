//! Build part 10.4: uploads and downloads, off unless the host turns them on.

mod fake;

use fake::{call, drive, el, page, Does, FakeBrowser, Model, PLAN};
use microagent::{Agent, Answer, Config, Effect, Level, Rules, Sends, Step};
use microagent_browser::Browser;
use serde_json::json;

const FORM: &str = "https://forms.test/claim";
const TASK: &str = "Send my invoice with the claim form at https://forms.test/claim";

fn forms() -> FakeBrowser {
    FakeBrowser::new().with(
        FORM,
        page(
            "Claim form.",
            vec![
                el("e1", json!({"role": "button", "label": "Choose file", "type": "file", "inForm": true}), Does::Nothing),
                el("e2", json!({"role": "link", "label": "Claim rules (PDF)", "href": "/rules.pdf", "download": "rules.pdf"}), Does::Nothing),
            ],
        ),
    )
}

fn agent(browser: Browser) -> Agent {
    Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(browser)], Rules::default(), vec![]).expect("the names are free")
}

fn upload(file: &str) -> String {
    call("browser_upload", json!({"element": "e1", "file": file}))
}

#[test]
fn each_upload_asks_naming_the_file_and_the_site() {
    let mut a = agent(Browser::new().uploads(&["invoice.pdf", "receipt.jpg"]));
    let mut b = forms();
    let mut model = Model::new(&[PLAN.to_owned(), call("browser_open", json!({"url": FORM})), upload("invoice.pdf"), upload("invoice.pdf"), upload("receipt.jpg"), r#"{"final":"ok"}"#.to_owned()]);
    let step = a.start(TASK, "");
    // The person allows the site for the task, and says yes to each upload.
    let run = drive(&mut a, step, &mut b, &mut model, |_| Answer::Task);
    assert!(matches!(run.end, Step::Done(_)));
    let uploads: Vec<_> = run.asked.iter().filter(|q| q.judged.tool == "browser_upload").collect();
    assert_eq!(uploads.len(), 3, "each upload asks, the same file again included");
    for q in &uploads {
        let j = &q.judged.judgement;
        assert!(j.effects.contains(&Effect::Send));
        assert_eq!(q.judged.verdict.level, Level::EveryTime);
        assert_eq!(q.offers, vec![Answer::Once, Answer::No], "never for the task");
        assert!(j.title.contains("https://forms.test"), "{}", j.title);
        assert_eq!(j.place, "https://forms.test");
        assert!(j.facts.iter().any(|f| f.name == "File" && (f.value == "invoice.pdf" || f.value == "receipt.jpg")));
        assert!(j.facts.iter().any(|f| f.name == "Site" && f.value == "https://forms.test"));
        assert!(matches!(&j.sends, Sends::Text(t) if t.contains(".pdf") || t.contains(".jpg")));
    }
    assert_eq!(b.uploaded, vec![("e1".into(), "invoice.pdf".into()), ("e1".into(), "invoice.pdf".into()), ("e1".into(), "receipt.jpg".into())]);
}

#[test]
fn only_a_file_the_person_gave_may_be_uploaded() {
    let mut a = agent(Browser::new().uploads(&["invoice.pdf"]));
    let mut b = forms();
    let mut model = Model::new(&[PLAN.to_owned(), call("browser_open", json!({"url": FORM})), upload("C:/Users/me/passwords.txt"), r#"{"final":"ok"}"#.to_owned()]);
    let step = a.start(TASK, "");
    let run = drive(&mut a, step, &mut b, &mut model, |_| Answer::Once);
    assert!(b.uploaded.is_empty());
    assert!(run.told("is not a file the person gave this task"));
    assert!(run.asked.iter().all(|q| q.judged.tool != "browser_upload"), "refused, not asked");
}

#[test]
fn without_the_host_turning_them_on_there_are_no_uploads_or_downloads() {
    let mut a = agent(Browser::new());
    let mut b = forms();
    let mut model = Model::new(&[PLAN.to_owned(), call("browser_open", json!({"url": FORM})), upload("invoice.pdf"), call("browser_download", json!({"element": "e2"})), r#"{"final":"ok"}"#.to_owned()]);
    let step = a.start(TASK, "");
    let run = drive(&mut a, step, &mut b, &mut model, |_| Answer::Once);
    assert!(b.uploaded.is_empty() && b.downloaded.is_empty());
    assert!(run.told("there is no tool called browser_upload"));
}

#[test]
fn a_download_makes_a_file_whose_text_is_outside() {
    let mut a = agent(Browser::new().downloads("C:/Users/me/Downloads/MicroAgent"));
    let mut b = forms();
    let mut model = Model::new(&[
        PLAN.to_owned(),
        call("browser_open", json!({"url": FORM})),
        // A click on the download link is refused: the download tool is named instead.
        call("browser_click", json!({"element": "e2"})),
        call("browser_download", json!({"element": "e2"})),
        r#"{"final":"ok"}"#.to_owned(),
    ]);
    let step = a.start(TASK, "");
    let run = drive(&mut a, step, &mut b, &mut model, |_| Answer::Once);
    assert!(run.told("that link downloads a file: use browser_download"));
    assert_eq!(b.downloaded, vec!["rules.pdf"]);
    assert!(!b.ran.contains(&"browser_click".to_owned()));
    // Without downloads turned on, the same click is unclear and asks, saying it downloads.
    let j = microagent_browser::judge_once("browser_click", json!({"element": "e2"}), json!({"page": FORM, "element": {"id": "e2", "role": "link", "label": "Rules", "href": "/rules.pdf", "download": "rules.pdf"}}), TASK).unwrap();
    assert!(j.judgement.facts.iter().any(|f| f.name == "Downloads"));
    assert_eq!(j.verdict.level, Level::Ask);
}
