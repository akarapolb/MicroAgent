//! How many output tokens the model may use for a reply (`--max-tokens`), and what happens when a
//! model spends them all before it answers: a model that reasons first can send back an empty
//! reply. The model here is a fake on 127.0.0.1 that answers with nothing and uses every token it
//! was allowed. No paid model is called.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};

use microagent_try::brain::Remote;
use serde_json::{json, Value};

const KEY_ENV: &str = "MICROAGENT_TRY_TOKENS_TEST_KEY";

/// A model that thinks until it runs out: empty content, every allowed token used. It keeps the
/// `max_tokens` of each request.
fn reasoning_model() -> (String, Arc<Mutex<Vec<u64>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut l = String::new();
                if r.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
                    break;
                }
                if let Some(v) = l.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body);
            let max = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["max_tokens"].as_u64()).unwrap_or(0);
            s2.lock().unwrap().push(max);
            let reply = json!({"choices": [{"message": {"role": "assistant", "content": ""}, "finish_reason": "length"}], "usage": {"prompt_tokens": 100, "completion_tokens": max}}).to_string();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    (url, seen)
}

fn remote(url: &str, max_tokens: Option<u32>) -> Remote {
    std::env::set_var(KEY_ENV, "sk-test-tokens");
    Remote { url: Remote::endpoint(url).unwrap(), model: "fake".into(), key_env: KEY_ENV.into(), cap: 1.0, price: (0.01, 0.01), spent: 0.0, max_tokens, timeout: None }
}

#[test]
fn the_agents_own_limit_is_kept_by_default() {
    let (url, seen) = reasoning_model();
    let _ = remote(&url, None).ask("system", "prompt", 800);
    assert_eq!(*seen.lock().unwrap(), [800]);
}

#[test]
fn max_tokens_gives_the_model_more_room() {
    let (url, seen) = reasoning_model();
    let _ = remote(&url, Some(4000)).ask("system", "prompt", 800);
    assert_eq!(*seen.lock().unwrap(), [4000]);
}

#[test]
fn an_empty_reply_that_used_every_token_says_why() {
    let (url, _) = reasoning_model();
    let why = remote(&url, None).ask("system", "prompt", 800).unwrap_err();
    assert!(why.contains("empty") && why.contains("800"), "{why}");
    assert!(why.contains("--max-tokens") && why.contains("reasoning"), "it says what to do: {why}");
}

fn run(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_microagent-try")).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout)
}

#[test]
fn max_tokens_is_checked() {
    assert!(run(&["--max-tokens", "4000"]).contains("--max-tokens goes with --model"));
    let base = ["--model", "http://127.0.0.1:9/v1", "--model-name", "m", "--cap", "1", "--price", "1,1", "--max-tokens"];
    for bad in ["0", "abc", "200000"] {
        let mut args = base.to_vec();
        args.push(bad);
        assert!(run(&args).contains("--max-tokens must be a whole number from 1 to 100000"), "{bad}");
    }
}
