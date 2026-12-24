//! How long one model call may take (`--timeout`, in seconds; 120 by default). A model that
//! reasons for a long time can need more. The model here is a fake on 127.0.0.1 that waits
//! before it answers. No paid model is called.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

use microagent_try::brain::Remote;
use serde_json::json;

const KEY_ENV: &str = "MICROAGENT_TRY_TIMEOUT_TEST_KEY";

/// A model that waits `delay` before it answers "done".
fn slow_model(delay: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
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
            std::thread::sleep(delay);
            let reply = json!({"choices": [{"message": {"role": "assistant", "content": "{\"final\":\"done\"}"}}], "usage": {"prompt_tokens": 10, "completion_tokens": 5}}).to_string();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    url
}

fn remote(url: &str, timeout: Option<u32>) -> Remote {
    std::env::set_var(KEY_ENV, "sk-test-timeout");
    Remote { url: Remote::endpoint(url).unwrap(), model: "fake".into(), key_env: KEY_ENV.into(), cap: 1.0, price: (0.01, 0.01), spent: 0.0, max_tokens: None, timeout }
}

#[test]
fn a_call_that_takes_too_long_says_how_to_wait_longer() {
    let url = slow_model(Duration::from_secs(4));
    let why = remote(&url, Some(1)).ask("system", "prompt", 800).unwrap_err();
    assert!(why.contains("1 second"), "it names the limit: {why}");
    assert!(why.contains("--timeout"), "it says what to do: {why}");
    assert!(!why.contains("sk-test-timeout"), "the key never shows: {why}");
}

#[test]
fn timeout_gives_a_slow_model_more_time() {
    let url = slow_model(Duration::from_secs(2));
    let reply = remote(&url, Some(10)).ask("system", "prompt", 800).unwrap();
    assert!(reply.text.contains("done"), "{}", reply.text);
}

fn run(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_microagent-try")).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout)
}

#[test]
fn timeout_is_checked() {
    assert!(run(&["--timeout", "300"]).contains("--timeout goes with --model"));
    let base = ["--model", "http://127.0.0.1:9/v1", "--model-name", "m", "--cap", "1", "--price", "1,1", "--timeout"];
    for bad in ["0", "abc", "4000"] {
        let mut args = base.to_vec();
        args.push(bad);
        assert!(run(&args).contains("--timeout must be a whole number of seconds from 1 to 3600"), "{bad}");
    }
    assert!(run(&["--help"]).contains("--timeout SECONDS"));
}
