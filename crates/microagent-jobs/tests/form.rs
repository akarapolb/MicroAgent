//! Step 11.2: the form of a job. When, what, what it may do, limits; anything unknown is refused.

mod common;

use common::START;
use microagent::{Config, Effect, Rules, Trigger};
use microagent_files::{Files, Folder};
use microagent_jobs::{Job, Late, Start, Waits, Watch, DAY};
use serde_json::{json, Value};

fn invoices() -> Value {
    json!({
        "id": "invoices", "name": "File invoices", "task": "File each new invoice in Invoices",
        "when": {"file": {"folder": "Inbox", "match": "*.pdf"}},
        "may": [{"extension": "files", "place": "Inbox -> Invoices", "effects": ["change"]}],
        "limits": {"per_day": 20, "calls": 15, "late": "run_once"},
        "made": START, "ends": START + 90 * DAY,
    })
}

fn read(v: &Value) -> Result<Job, String> {
    Job::from_json(&v.to_string())
}

#[test]
fn a_job_says_when_what_what_it_may_do_and_its_limits() {
    let job = read(&invoices()).unwrap();
    assert_eq!(job.start, Start::On(Watch::file("Inbox", "*.pdf")));
    assert_eq!(job.task, "File each new invoice in Invoices");
    assert_eq!(job.may.len(), 1);
    assert_eq!((job.may[0].extension.as_str(), job.may[0].place.as_str(), job.may[0].effects.clone()), ("files", "Inbox -> Invoices", vec![Effect::Change]));
    assert_eq!((job.limits.per_day, job.limits.calls, job.limits.late, job.limits.hold_days), (20, 15, Late::RunOnce, 3));
    assert_eq!(Job::from_json(&job.to_json()), Ok(job.clone()), "read back as written");

    let mut daily = invoices();
    daily["when"] = json!({"daily": [9, 0]});
    assert_eq!(read(&daily).unwrap().start, Start::Every(Trigger::Daily { hour: 9, minute: 0 }));
}

#[test]
fn a_job_with_an_unknown_permission_is_refused() {
    let refused = |f: &dyn Fn(&mut Value)| {
        let mut v = invoices();
        f(&mut v);
        read(&v).expect_err(&format!("{v}"))
    };
    assert!(refused(&|v| v["may"][0]["effects"] = json!(["teleport"])).contains("\"teleport\" is unknown"));
    assert!(refused(&|v| v["may"][0]["effects"] = json!(["send"])).contains("asks the person every time"));
    assert!(refused(&|v| v["may"][0]["effects"] = json!(["delete"])).contains("asks the person every time"));
    assert!(refused(&|v| v["may"][0]["effects"] = json!(["change", "buy"])).contains("\"buy\""));
    assert!(refused(&|v| v["may"][0]["effects"] = json!([])).contains("lists its effects"));
    assert!(refused(&|v| v["may"][0]["place"] = json!("")).contains("place"));
    assert!(refused(&|v| v["may"][0]["pattern"] = json!("Inbox*")).contains("\"pattern\""));
    assert!(refused(&|v| v["may"][0]["extension"] = json!("host")).contains("no permissions"));
    assert!(refused(&|v| v["may"] = json!({"extension": "files"})).contains("list"));
    // A word this version does not know may have been a limit: never ignored.
    assert!(refused(&|v| v["limits"]["max_spend"] = json!(100)).contains("\"max_spend\""));
    assert!(refused(&|v| v["also"] = json!(true)).contains("\"also\""));
    assert!(refused(&|v| v["limits"]["late"] = json!("catch_up")).contains("catch_up"));
    assert!(refused(&|v| v["limits"]["per_day"] = json!(0)).contains("per_day"));

    // An extension that is not installed is unknown too.
    let mut v = invoices();
    v["may"][0]["extension"] = json!("mail");
    let job = read(&v).unwrap();
    let only_files = vec![Box::new(Files::new(vec![Folder::new("Inbox", "/h/Inbox")])) as Box<dyn microagent::Extension>];
    let err = job.agent(Config::default(), vec![], only_files, Rules::default()).err().expect("refused");
    assert!(matches!(&err, microagent::AgentError::Extension { why, .. } if why.contains("\"mail\", which is not installed")), "{err:?}");
}

#[test]
fn every_job_has_an_end_date_within_a_year() {
    let mut v = invoices();
    v.as_object_mut().unwrap().remove("ends");
    assert!(read(&v).unwrap_err().contains("end date"));
    v["ends"] = json!(START);
    assert!(read(&v).is_err());
    v["ends"] = json!(START + 367 * DAY);
    assert!(read(&v).is_err());
    v["ends"] = json!(START + 366 * DAY);
    assert!(read(&v).is_ok());
}

#[test]
fn a_run_gets_the_jobs_permissions_and_limit_and_no_plan() {
    let job = read(&invoices()).unwrap();
    let a = job
        .agent(Config::default(), vec![], vec![Box::new(Files::new(vec![Folder::new("Inbox", "/h/Inbox"), Folder::new("Invoices", "/h/Invoices")])), Box::new(Waits)], Rules::default())
        .unwrap();
    assert_eq!(a.grants(), job.may.as_slice());
    let cfg = job.config(Config::default());
    assert!(!cfg.require_plan);
    assert_eq!(cfg.max_calls, 15);
}
