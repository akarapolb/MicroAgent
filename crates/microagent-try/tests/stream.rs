//! The model's reply as it arrives. On the page a chat asks the model for a stream, and each step
//! of `go` shows what has come so far: the answer itself when the model is writing a final one.
//! Stop ends a call that is still streaming at once, and counts the most it could have cost. A
//! model that does not stream still works: its whole reply comes at once. The models here are
//! fakes on 127.0.0.1; no paid model is called.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use microagent::Config;
use microagent_try::brain::{Brain, Remote};
use microagent_try::chat_setup;
use microagent_try::wire::Runner;
use serde_json::{json, Value};

const KEY_ENV: &str = "MICROAGENT_TRY_STREAM_TEST_KEY";
const PARTS: &[&str] = &[r#"{"final":"Hel"#, "lo there", r#", friend."}"#];

/// A model that streams `PARTS`, `gap` apart, then its token use. With `stream: false` it answers
/// as a model that cannot stream: the whole reply in one JSON body. It keeps each request body.
fn model(gap: Duration, stream: bool) -> (String, Arc<Mutex<Vec<Value>>>) {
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
            s2.lock().unwrap().push(serde_json::from_slice(&body).unwrap_or(Value::Null));
            let usage = json!({"prompt_tokens": 1000, "completion_tokens": 20});
            if !stream {
                let reply = json!({"choices": [{"message": {"role": "assistant", "content": PARTS.concat()}}], "usage": usage}).to_string();
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
                close(&s, &mut r);
                continue;
            }
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
            for p in PARTS {
                let chunk = json!({"choices": [{"index": 0, "delta": {"content": p}}]});
                if write!(s, "data: {chunk}\n\n").and_then(|_| s.flush()).is_err() {
                    break;
                }
                std::thread::sleep(gap);
            }
            let _ = write!(s, "data: {}\n\ndata: [DONE]\n\n", json!({"choices": [], "usage": usage}));
            close(&s, &mut r);
        }
    });
    (url, seen)
}

/// Ends the reply and waits for curl to hang up, so the connection closes cleanly: on Windows a
/// socket closed first can be reset before curl reads the end.
fn close(s: &std::net::TcpStream, r: &mut impl Read) {
    let _ = s.shutdown(std::net::Shutdown::Write);
    let _ = r.read_to_end(&mut Vec::new());
}

fn remote(url: &str) -> Remote {
    std::env::set_var(KEY_ENV, "sk-test-stream");
    Remote { url: Remote::endpoint(url).unwrap(), model: "fake".into(), key_env: KEY_ENV.into(), cap: 1.0, price: (1.0, 1.0), spent: 0.0, max_tokens: None, timeout: None }
}

#[test]
fn a_streamed_reply_shows_its_text_before_it_ends() {
    let (url, seen) = model(Duration::from_millis(400), true);
    let mut r = remote(&url);
    let call = r.start("system", "prompt", 800, true).unwrap();
    let begun = Instant::now();
    while call.so_far().is_empty() && begun.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(call.so_far(), PARTS[0], "the first part, before the rest");
    assert!(!call.is_done(), "the rest is still on its way");
    let reply = r.finish(call).unwrap();
    assert_eq!(reply.text, PARTS.concat());
    assert!((r.spent - 1020.0 / 1e6).abs() < 1e-12, "the token use at the end is counted: {}", r.spent);
    let body = &seen.lock().unwrap()[0];
    assert_eq!(body["stream"], true, "{body}");
    assert_eq!(body["stream_options"]["include_usage"], true, "so the cap can be kept: {body}");
}

#[test]
fn a_model_that_does_not_stream_still_answers() {
    let (url, _) = model(Duration::ZERO, false);
    let mut r = remote(&url);
    let call = r.start("system", "prompt", 800, true).unwrap();
    let reply = r.finish(call).unwrap();
    assert_eq!(reply.text, PARTS.concat());
    assert!(r.spent > 0.0);
}

#[test]
fn ask_does_not_stream() {
    let (url, seen) = model(Duration::ZERO, false);
    let reply = remote(&url).ask("system", "prompt", 800).unwrap();
    assert_eq!(reply.text, PARTS.concat());
    assert!(seen.lock().unwrap()[0].get("stream").is_none());
}

#[test]
fn cancel_counts_the_most_the_call_could_have_cost() {
    let (url, _) = model(Duration::from_secs(3), true);
    let mut r = remote(&url);
    let call = r.start("system", "prompt", 800, true).unwrap();
    let begun = Instant::now();
    r.cancel(call);
    assert!(begun.elapsed() < Duration::from_secs(2), "it ends now, not when the model does");
    // Never less than every output token allowed: the cap errs on the side of spending less.
    assert!(r.spent >= 800.0 / 1e6, "{}", r.spent);
}

fn streamed_chat(url: &str) -> Runner<'static> {
    let config = Config { chat: true, ..Config::default() };
    let brain = Brain::Shared(Rc::new(RefCell::new(remote(url))));
    Runner::new(chat_setup("shop", None).unwrap(), config, brain).with_task("Say hello").with_pace().with_stream()
}

#[test]
fn a_streamed_chat_shows_the_answer_as_it_arrives() {
    let (url, _) = model(Duration::from_millis(400), true);
    let mut r = streamed_chat(&url);
    let v = r.start();
    assert_eq!(v["working"]["next"], "model", "{v}");
    let mut seen = Vec::new();
    let begun = Instant::now();
    let mut v = r.go();
    while !v["working"].is_null() && begun.elapsed() < Duration::from_secs(10) {
        assert!(v["error"].is_null(), "{v}");
        seen.push(v["working"]["answer"].as_str().unwrap_or("").to_owned());
        v = r.go();
    }
    assert_eq!(v["done"], true, "{v}");
    assert!(v["log"].to_string().contains("Hello there, friend."), "{v}");
    assert!(seen.iter().any(|a| a == "Hel"), "the answer showed while it arrived: {seen:?}");
    assert!(seen.iter().any(|a| a == "Hello there"), "{seen:?}");
}

#[test]
fn stop_ends_a_streaming_call_now() {
    let (url, _) = model(Duration::from_secs(3), true);
    let mut r = streamed_chat(&url);
    r.start();
    let v = r.go();
    assert_eq!(v["working"]["next"], "model", "still streaming: {v}");
    assert!(r.say("more").get("error").is_some_and(|e| !e.is_null()), "no new message while the model writes");
    let begun = Instant::now();
    let v = r.stop();
    assert!(begun.elapsed() < Duration::from_secs(2), "Stop does not wait for the model");
    assert_eq!(v["done"], true, "{v}");
    assert!(v["working"].is_null(), "{v}");
    assert!(v["log"].to_string().contains(r#""do":"stop""#), "{v}");
    assert!(r.go()["error"].as_str().unwrap_or("").contains("not at work"));
}
