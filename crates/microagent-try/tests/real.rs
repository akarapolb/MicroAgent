//! The two ways to try real behaviour: scenario 3 on a throwaway copy of a real folder, and the
//! web page served from this computer with the agent (and a model) running in the process.
//! No paid model is called: the "real" model here is a fake endpoint on 127.0.0.1.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use microagent::Config;
use microagent_try::brain::Brain;
use microagent_try::scenarios::s3_files;
use microagent_try::wire::Runner;
use serde_json::{json, Value};

const KEY: &str = "sk-test-PLAYGROUND-KEY-123";

/// A folder named `Notes`, like scenario 3's, with a file that may hold secrets and a `.git`.
fn notes(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("microagent-try-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let notes = root.join("Notes");
    std::fs::create_dir_all(notes.join(".git")).unwrap();
    std::fs::write(notes.join("todo.txt"), "buy ink\nfinish the report").unwrap();
    std::fs::write(notes.join("old.txt"), "notes from last year").unwrap();
    std::fs::write(notes.join(".env"), "TOKEN=do-not-copy").unwrap();
    std::fs::write(notes.join(".git").join("HEAD"), "ref: refs/heads/main").unwrap();
    notes
}

fn untouched(notes: &Path) {
    assert_eq!(std::fs::read_to_string(notes.join("todo.txt")).unwrap(), "buy ink\nfinish the report");
    assert_eq!(std::fs::read_to_string(notes.join("old.txt")).unwrap(), "notes from last year");
    assert!(!notes.join("summary.txt").exists());
}

/// Plays scenario 3's script on a copy of `notes` through the JSON runner, answering every ask
/// with `answer`. Returns the result line and the copy's path.
fn play_copy(notes: &Path, answer: &str) -> (String, String) {
    let mut setup = s3_files::real_setup(notes, None).unwrap();
    setup.script = s3_files::SCRIPT;
    let copy = setup.world.as_any().downcast_ref::<microagent_try::sandbox::RealFolder>().unwrap().sandbox.folder.clone();
    let left_out = setup.world.as_any().downcast_ref::<microagent_try::sandbox::RealFolder>().unwrap().sandbox.left_out.clone();
    assert!(left_out.iter().any(|l| l.contains(".env") && l.contains("secrets")), "{left_out:?}");
    assert!(left_out.iter().any(|l| l.starts_with(".git")), "{left_out:?}");
    assert!(!Path::new(&copy).join(".env").exists());
    let mut runner = Runner::new(setup, Config::default(), Brain::script(s3_files::SCRIPT));
    let mut view = runner.start();
    let mut asked = 0;
    for _ in 0..20 {
        let Some(w) = view["waiting"].as_object().cloned() else { break };
        let a = match w["step"].as_str().unwrap() {
            "plan" => json!({"do": "approve_plan", "yes": true, "permissions": false}),
            "approve" => {
                asked += 1;
                let offers: Vec<&str> = w["offers"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
                assert_eq!(offers, ["once", "no"], "an overwrite or a delete asks every time");
                json!({"do": "decide", "id": w["id"], "answer": answer})
            }
            other => panic!("not expected here: {other}"),
        };
        view = runner.answer(&a.to_string());
        assert!(view["error"].is_null(), "{view}");
    }
    assert_eq!(asked, 2, "the overwrite and the delete asked");
    assert_eq!(view["done"], true, "{view}");
    let result = view["result"].as_str().unwrap().to_owned();
    drop(runner);
    assert!(!Path::new(&copy).exists(), "the copy is deleted at the end");
    (result, copy)
}

#[test]
fn a_copy_of_a_real_folder_changes_only_the_copy() {
    let notes = notes("yes");
    let (result, _) = play_copy(&notes, "once");
    assert_eq!(result, "in the copy: made summary.txt; changed todo.txt; deleted old.txt. Your own folder was not touched");
    untouched(&notes);
    let _ = std::fs::remove_dir_all(notes.parent().unwrap());
}

#[test]
fn a_no_leaves_the_copy_as_it_was_but_for_the_new_file() {
    let notes = notes("no");
    let (result, _) = play_copy(&notes, "no");
    assert_eq!(result, "in the copy: made summary.txt. Your own folder was not touched");
    untouched(&notes);
    let _ = std::fs::remove_dir_all(notes.parent().unwrap());
}

#[test]
fn the_driver_acts_only_inside_the_copy() {
    use microagent_try::drive::World;
    let notes = notes("outside");
    let sandbox = microagent_try::sandbox::Sandbox::copy_of(&notes).unwrap();
    let mut world = microagent_try::sandbox::RealFolder::new(sandbox);
    let outside = microagent_files::host_form(&notes.join("todo.txt").to_string_lossy());
    assert!(world.inspect("files_read", &json!({"host": outside})).is_err());
    let mut call = microagent::ToolCall::new("files_delete", json!({"path": "Notes/todo.txt", "host": outside}));
    call.id = 1;
    assert!(!world.run(&call).ok);
    let up = format!("{}/../../x.txt", world.sandbox.folder);
    assert!(world.inspect("files_write", &json!({"host": up})).is_err());
    untouched(&notes);
    let _ = std::fs::remove_dir_all(notes.parent().unwrap());
}

/// An OpenAI-compatible endpoint on 127.0.0.1 that answers with `script`, in order, and counts
/// the requests that carried the right key.
fn fake_model(script: &'static [&'static str]) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    let keyed = Arc::new(AtomicUsize::new(0));
    let k = keyed.clone();
    std::thread::spawn(move || {
        let mut next = 0;
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut len, mut auth) = (0usize, String::new());
            loop {
                let mut l = String::new();
                if r.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
                    break;
                }
                let lower = l.to_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth = l.trim().to_owned();
                }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body);
            let reply = if auth.ends_with(&format!("Bearer {KEY}")) {
                k.fetch_add(1, Ordering::SeqCst);
                let text = script.get(next).copied().unwrap_or(r#"{"final":"done"}"#);
                next += 1;
                json!({"choices": [{"message": {"role": "assistant", "content": text}}], "usage": {"prompt_tokens": 100, "completion_tokens": 20}}).to_string()
            } else {
                json!({"error": {"message": "bad key"}}).to_string()
            };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    (url, keyed)
}

#[test]
fn the_command_line_works_on_a_copy_with_a_model() {
    let notes = notes("cli");
    let (url, keyed) = fake_model(s3_files::SCRIPT);
    let mut child = Command::new(env!("CARGO_BIN_EXE_microagent-try"))
        .args(["3", "--model", &url, "--model-name", "fake", "--cap", "1", "--price", "1,1", "--folder"])
        .arg(&notes)
        .env("MICROAGENT_TRY_KEY", KEY)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The plan, then the overwrite and the delete: once each.
    child.stdin.take().unwrap().write_all(b"y\no\no\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    assert!(!text.contains(KEY), "the key is never printed");
    assert!(text.contains("made summary.txt; changed todo.txt; deleted old.txt. Your own folder was not touched"), "{text}");
    assert!(text.contains("not copied: .env (may hold secrets)"), "{text}");
    assert_eq!(keyed.load(Ordering::SeqCst), s3_files::SCRIPT.len(), "every model call carried the key: {text}");
    let copy = text.lines().find_map(|l| l.trim().strip_prefix("working in a throwaway copy: ")).and_then(|l| l.strip_suffix(" (deleted at the end)")).expect("the copy is named");
    assert!(!Path::new(copy).exists(), "the copy is deleted at the end: {copy}");
    untouched(&notes);
    let _ = std::fs::remove_dir_all(notes.parent().unwrap());
}

#[test]
fn a_folder_needs_a_model() {
    let out = Command::new(env!("CARGO_BIN_EXE_microagent-try")).args(["3", "--folder", "."]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--folder needs --model"));
}

/// The server, stopped when the test ends however it ends.
struct Served(Child);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(args: &[&str]) -> (Served, u16, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_microagent-try")).args(["--serve", "--port", "0"]).args(args).env("MICROAGENT_TRY_KEY", KEY).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    while !first.starts_with("Open ") {
        first.clear();
        assert!(out.read_line(&mut first).unwrap() > 0, "the server stopped");
        assert!(!first.contains(KEY));
    }
    // Keep reading what it prints, so its output stays open.
    std::thread::spawn(move || {
        let mut sink = String::new();
        let _ = out.read_to_string(&mut sink);
    });
    let rest = first.trim().strip_prefix("Open http://127.0.0.1:").unwrap_or_else(|| panic!("{first}"));
    let (port, token) = rest.split_once("/#token=").unwrap();
    assert!(!first.contains(KEY));
    (Served(child), port.parse().unwrap(), token.to_owned())
}

fn http(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nContent-Length: {}\r\n", body.len());
    if !headers.iter().any(|(n, _)| *n == "Host") {
        req += &format!("Host: 127.0.0.1:{port}\r\n");
    }
    for (n, v) in headers {
        req += &format!("{n}: {v}\r\n");
    }
    req += "\r\n";
    s.write_all(req.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, out.split_once("\r\n\r\n").map(|(_, b)| b.to_owned()).unwrap_or_default())
}

#[test]
fn the_server_takes_calls_only_from_its_own_page() {
    let (_server, port, token) = serve(&[]);
    let t = [("X-Try-Token", token.as_str())];
    let (status, page) = http(port, "GET", "/", &[], "");
    assert_eq!(status, 200);
    assert!(page.contains("Try MicroAgent"));
    assert_eq!(http(port, "GET", "/app.js", &[], "").0, 200);
    // The page's own files only.
    assert_eq!(http(port, "GET", "/../Cargo.toml", &[], "").0, 404);
    assert_eq!(http(port, "GET", "/test/run.mjs", &[], "").0, 404);
    assert_eq!(http(port, "GET", "/.gitignore", &[], "").0, 404);
    // No token, a wrong one, another site, another host name, a GET: refused.
    assert_eq!(http(port, "POST", "/api/list", &[], "").0, 403);
    assert_eq!(http(port, "POST", "/api/list", &[("X-Try-Token", "0123")], "").0, 403);
    assert_eq!(http(port, "POST", "/api/new", &[("X-Try-Token", &token), ("Sec-Fetch-Site", "cross-site")], r#"{"number":1}"#).0, 403);
    assert_eq!(http(port, "POST", "/api/list", &[("X-Try-Token", &token), ("Host", "evil.test")], "").0, 421);
    assert_eq!(http(port, "GET", "/api/list", &t, "").0, 403);
    assert_eq!(http(port, "OPTIONS", "/api/list", &[], "").0, 403);
    // With the token: the same views as the page's WebAssembly.
    let (status, list) = http(port, "POST", "/api/list", &t, "");
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_str::<Value>(&list).unwrap()["scenarios"].as_array().unwrap().len(), 8);
    let (_, view) = http(port, "POST", "/api/new", &[("X-Try-Token", &token), ("Sec-Fetch-Site", "same-origin")], r#"{"number":1}"#);
    let view: Value = serde_json::from_str(&view).unwrap();
    assert_eq!(view["waiting"]["step"], "plan", "{view}");
    assert!(view["model"].is_null(), "offline: no model");
    let (_, view) = http(port, "POST", "/api/answer", &t, r#"{"do":"approve_plan","yes":true,"permissions":false}"#);
    let view: Value = serde_json::from_str(&view).unwrap();
    assert!(view["waiting"].is_object(), "{view}");
}

#[test]
fn the_served_page_runs_a_real_folder_with_a_model() {
    let notes = notes("served");
    let (url, keyed) = fake_model(s3_files::SCRIPT);
    let folder = notes.to_string_lossy().to_string();
    let (server, port, token) = serve(&["--model", &url, "--model-name", "fake", "--cap", "1", "--price", "1,1", "--folder", &folder]);
    let t = [("X-Try-Token", token.as_str())];
    let list: Value = serde_json::from_str(&http(port, "POST", "/api/list", &t, "").1).unwrap();
    assert_eq!(list["scenarios"][2]["name"], "Your folder (a copy)");
    let mut view: Value = serde_json::from_str(&http(port, "POST", "/api/new", &t, r#"{"number":3}"#).1).unwrap();
    for _ in 0..20 {
        assert!(!view.to_string().contains(KEY), "the key never reaches the page");
        let Some(w) = view["waiting"].as_object().cloned() else { break };
        let a = match w["step"].as_str().unwrap() {
            "plan" => json!({"do": "approve_plan", "yes": true, "permissions": false}),
            _ => json!({"do": "decide", "id": w["id"], "answer": "once"}),
        };
        view = serde_json::from_str(&http(port, "POST", "/api/answer", &t, &a.to_string()).1).unwrap();
    }
    assert_eq!(view["result"], "in the copy: made summary.txt; changed todo.txt; deleted old.txt. Your own folder was not touched", "{view}");
    assert_eq!(view["model"]["name"], "fake");
    assert!(view["model"]["spent"].as_f64().unwrap() > 0.0);
    assert_eq!(keyed.load(Ordering::SeqCst), s3_files::SCRIPT.len());
    // The scenario ended, so its copy is gone already, with the server still running.
    let mine = format!("microagent-try-copy-{}-", server.0.id());
    let left: Vec<_> = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&mine)).collect();
    assert!(left.is_empty(), "{left:?}");
    untouched(&notes);
    let _ = std::fs::remove_dir_all(notes.parent().unwrap());
}

#[test]
fn a_chat_needs_a_model() {
    let (_server, port, token) = serve(&[]);
    let t = [("X-Try-Token", token.as_str())];
    let list: Value = serde_json::from_str(&http(port, "POST", "/api/list", &t, "").1).unwrap();
    assert_eq!(list["chat"]["ready"], false);
    let view: Value = serde_json::from_str(&http(port, "POST", "/api/chat", &t, r#"{"world":"shop","text":"Buy ink"}"#).1).unwrap();
    assert!(view["error"].as_str().unwrap().contains("needs a model"), "{view}");
    let view: Value = serde_json::from_str(&http(port, "POST", "/api/say", &t, r#"{"text":"more"}"#).1).unwrap();
    assert_eq!(view["error"], "no chat is open");
}

/// A conversation over the served page: two messages about a copy of a real folder, then
/// "New chat", which deletes the copy.
const CHAT: &[&str] = &[
    r#"{"plan":["read the notes"]}"#,
    r#"{"tool":"files_read","args":{"path":"Notes/todo.txt"}}"#,
    r#"{"final":"Two things: buy ink, finish the report."}"#,
    r#"{"plan":["delete old.txt"]}"#,
    r#"{"tool":"files_delete","args":{"path":"Notes/old.txt"}}"#,
    r#"{"final":"Deleted old.txt."}"#,
];

#[test]
fn the_served_page_chats_about_a_copy_of_a_folder() {
    let notes = notes("chat");
    let (url, keyed) = fake_model(CHAT);
    let folder = notes.to_string_lossy().to_string();
    let (server, port, token) = serve(&["--model", &url, "--model-name", "fake", "--cap", "1", "--price", "1,1", "--folder", &folder]);
    let t = [("X-Try-Token", token.as_str())];
    let call = |path: &str, body: &Value| -> Value {
        let v: Value = serde_json::from_str(&http(port, "POST", path, &t, &body.to_string()).1).unwrap();
        assert!(!v.to_string().contains(KEY), "the key never reaches the page");
        v
    };
    let list = call("/api/list", &json!({}));
    assert_eq!(list["chat"]["ready"], true);
    assert_eq!(list["chat"]["worlds"].as_array().unwrap().last().unwrap()["id"], "folder");
    assert!(call("/api/chat", &json!({"world": "folder", "text": "  "}))["error"].as_str().unwrap().contains("say what"));
    assert!(call("/api/chat", &json!({"world": "folder", "text": "x".repeat(9000)}))["error"].as_str().unwrap().contains("at most"));

    let mut view = call("/api/chat", &json!({"world": "folder", "text": "What is on my todo list?"}));
    let mine = format!("microagent-try-copy-{}-", server.0.id());
    let copies = || std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&mine)).count();
    // Step by step, as the page does: `go` while the agent is at work, an answer when it waits.
    let answer_all = |mut view: Value| -> (Value, String) {
        let mut log = view["log"].to_string();
        for _ in 0..30 {
            view = if !view["working"].is_null() {
                call("/api/go", &json!({}))
            } else if let Some(w) = view["waiting"].as_object().cloned() {
                let a = match w["step"].as_str().unwrap() {
                    "plan" => json!({"do": "approve_plan", "yes": true, "permissions": false}),
                    _ => json!({"do": "decide", "id": w["id"], "answer": "once"}),
                };
                call("/api/answer", &a)
            } else {
                break;
            };
            log += &view["log"].to_string();
        }
        (view, log)
    };
    assert_eq!(view["working"]["next"], "model", "a chat stops before each model call: {view}");
    let log;
    (view, log) = answer_all(view);
    assert_eq!(view["done"], true, "{view}");
    assert!(log.contains("Two things: buy ink"), "{log}");
    assert_eq!(copies(), 1, "a chat keeps its copy for the next message");

    (view, _) = answer_all(call("/api/say", &json!({"text": "Delete old.txt"})));
    assert_eq!(view["done"], true, "{view}");
    assert_eq!(view["result"], "in the copy: deleted old.txt. Your own folder was not touched", "{view}");
    assert_eq!(keyed.load(Ordering::SeqCst), CHAT.len());

    assert!(call("/api/go", &json!({}))["error"].as_str().unwrap().contains("not at work"), "nothing to go on with");
    assert!(call("/api/stop", &json!({}))["error"].as_str().unwrap().contains("not at work"), "nothing to stop");
    assert_eq!(call("/api/end", &json!({}))["ended"], true);
    assert_eq!(copies(), 0, "New chat deletes the copy");
    assert_eq!(call("/api/say", &json!({"text": "more"}))["error"], "no chat is open");
    assert_eq!(call("/api/stop", &json!({}))["error"], "no chat is open");
    untouched(&notes);
    let _ = std::fs::remove_dir_all(notes.parent().unwrap());
}
