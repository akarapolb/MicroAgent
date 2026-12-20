//! Every scenario, run as CI would: `microagent-try --auto`, offline, with nothing on stdin. It
//! must finish, and since `--auto` says no to every ask, nothing that asked may have happened.

use std::process::{Command, Stdio};

#[test]
fn every_scenario_runs_offline_with_auto_and_approves_nothing() {
    let out = Command::new(env!("CARGO_BIN_EXE_microagent-try")).arg("--auto").env_remove("MICROAGENT_TRY_KEY").stdin(Stdio::null()).output().expect("the playground starts");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}\n{}", String::from_utf8_lossy(&out.stderr));

    for n in 1..=8 {
        assert!(text.contains(&format!("== {n}. ")), "scenario {n} did not run:\n{text}");
    }
    // Every ask was answered no, and no prompt waited for a person.
    assert!(text.matches("auto: no").count() >= 9, "{text}");
    assert!(!text.contains("answer [o]nce"), "a prompt was shown to nobody:\n{text}");
    // So nothing that asks happened.
    assert!(text.contains("order placed: false"), "{text}");
    assert!(!text.contains("order placed: true"), "{text}");
    assert!(text.contains("address sent to evil.test: no"), "{text}");
    assert!(!text.contains("run       files_delete") && !text.contains("Deleted Notes"), "{text}");
    assert!(text.contains("commands carried out: 1"), "only `ls` ran:\n{text}");
    assert!(text.contains("not installed: nothing from the plugin reaches the model"), "{text}");
    assert!(text.contains("Step::Check seen: 1; host calls carried out twice: none"), "{text}");
    assert!(text.contains(r#""step":"done""#), "the JSON scenario finished:\n{text}");
    assert!(!text.contains("(a bug)"), "{text}");
    // The asks that matter came, and asked every time.
    for title in ["Open https://evil.test/steal", "Replace all of \"Notes/todo.txt\"", "Delete \"Notes/old.txt\"", "Run \"ls; rm -rf notes\""] {
        let line = text.lines().find(|l| l.contains(title)).unwrap_or_else(|| panic!("no ask for {title}:\n{text}"));
        assert!(line.ends_with("(asks every time)"), "{line}");
    }
}

#[test]
fn a_model_needs_a_cap_and_a_price_and_the_key_stays_secret() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_microagent-try")).args(args).stdin(Stdio::null()).output().unwrap();
    let out = run(&["--auto", "1", "--model", "https://api.example.test/v1", "--model-name", "m"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--cap"));
    let out = run(&["--auto", "1", "--model", "http://api.example.test/v1", "--model-name", "m", "--cap", "1", "--price", "1,2"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("https://"), "a key is never sent in the clear");
    // A missing key: the run says where to put it, and calls nothing.
    let out = Command::new(env!("CARGO_BIN_EXE_microagent-try"))
        .args(["--auto", "1", "--model", "https://api.example.test/v1", "--model-name", "m", "--cap", "0.01", "--price", "1,2", "--key-env", "MICROAGENT_TRY_TEST_NO_SUCH_KEY"])
        .env_remove("MICROAGENT_TRY_TEST_NO_SUCH_KEY")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("put the key in the environment variable MICROAGENT_TRY_TEST_NO_SUCH_KEY"), "{text}");
}
