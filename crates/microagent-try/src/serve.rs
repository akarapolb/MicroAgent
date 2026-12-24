//! The web page, served from this computer, with a real model (`--serve`). The page and its
//! buttons are the same; what changes is where the agent runs: here, in this process, with the
//! model behind `--model`. The key stays in this process's environment: the page never sees it,
//! and only the same step and answer JSON the offline page uses goes back and forth.
//!
//! The server listens on 127.0.0.1 only. Every call to `/api/` must carry a token made fresh at
//! each start and printed once, in the address to open (after `#`, so it is never sent in a
//! request line or a referrer). With the token in a header of its own, a page from another
//! site cannot make the call: its browser has to ask first, and this server never says yes.
//! A request for another host name is refused too, so a name that points at 127.0.0.1 is no way
//! in. Every approval still comes from a button the person clicks.
//!
//! Besides the scenarios, a chat: `chat` starts one with the person's own task in a world they
//! picked, `say` sends the next message to the same agent and world, and `end` drops them (a copy
//! of a folder with them). A chat needs `--model`: the scripted model only knows its scenarios.
//! A chat goes step by step: each call stops before the next model call or the next call the
//! agent would carry out, and the page sends `go` for it, or `stop` to end the message there.
//! Its model calls stream: each `go` while the model writes waits at most 0.4 s and says what has
//! come so far, so the page shows the answer as it arrives and Stop ends a call at once.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::brain::{Brain, Remote};
use crate::wire::Runner;
use crate::{chat_setup, chat_worlds, config_for, scenarios, setup_of};

/// The biggest request body taken.
const MAX_BODY: usize = 1024 * 1024;

/// The longest message a person may send in a chat, in characters.
const MAX_MESSAGE: usize = 8000;

pub struct Server {
    /// The folder the page is served from.
    pub web: PathBuf,
    pub remote: Option<Rc<RefCell<Remote>>>,
    pub folder: Option<PathBuf>,
    pub task: Option<String>,
    token: String,
    port: u16,
    runner: Option<Runner<'static>>,
    /// The runner is a chat: it stays after each message, until the person starts another.
    chatting: bool,
}

/// A token nobody else can guess: hashed from the process's random hashing keys, the time and
/// the process id, 256 bits.
fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    (0..4u8)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(nanos);
            h.write_u32(std::process::id());
            h.write_u8(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut r = BufReader::new(stream);
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next()?.to_owned(), parts.next()?.to_owned());
    let mut headers = Vec::new();
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? == 0 || headers.len() > 100 {
            return None;
        }
        let l = l.trim_end();
        if l.is_empty() {
            break;
        }
        let (n, v) = l.split_once(':')?;
        headers.push((n.trim().to_owned(), v.trim().to_owned()));
    }
    let len: usize = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    if len > MAX_BODY {
        return None;
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    Some(Request { method, path, headers, body: String::from_utf8(body).ok()? })
}

fn respond(mut stream: &TcpStream, status: &str, kind: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

impl Server {
    pub fn new(web: PathBuf, remote: Option<Remote>, folder: Option<PathBuf>, task: Option<String>) -> Server {
        Server { web, remote: remote.map(|r| Rc::new(RefCell::new(r))), folder, task, token: new_token(), port: 0, runner: None, chatting: false }
    }

    /// Listens on 127.0.0.1 at `port` (0: any free one), prints the address to open, and serves
    /// until the process is stopped.
    pub fn run(mut self, port: u16) -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        self.port = listener.local_addr()?.port();
        println!("Open http://127.0.0.1:{}/#token={}", self.port, self.token);
        println!("(the token lets only that page drive the agent; stop the server with Ctrl+C)");
        let _ = std::io::stdout().flush();
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            // A connection the browser opens ahead and never uses must not hold the server up.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            if let Some(req) = read_request(&stream) {
                self.handle(&stream, &req);
            }
        }
        Ok(())
    }

    fn handle(&mut self, stream: &TcpStream, req: &Request) {
        // Only this server's own names: a name someone else points at 127.0.0.1 is refused.
        let host_ok = req.header("host").is_some_and(|h| h == format!("127.0.0.1:{}", self.port) || h == format!("localhost:{}", self.port));
        if !host_ok {
            return respond(stream, "421 Misdirected Request", "text/plain", b"wrong host");
        }
        if let Some(api) = req.path.strip_prefix("/api/") {
            // Another site's page: its browser asks first (OPTIONS), and is told no.
            let same_site = !matches!(req.header("sec-fetch-site"), Some(s) if s != "same-origin");
            let token_ok = req.header("x-try-token").is_some_and(|t| t.len() == self.token.len() && t.bytes().zip(self.token.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0);
            if req.method != "POST" || !same_site || !token_ok {
                return respond(stream, "403 Forbidden", "text/plain", b"not allowed");
            }
            let body = self.api(api, &req.body).to_string();
            return respond(stream, "200 OK", "application/json", body.as_bytes());
        }
        if req.method != "GET" {
            return respond(stream, "405 Method Not Allowed", "text/plain", b"GET only");
        }
        self.file(stream, &req.path);
    }

    /// The page's own files, and nothing else: no `..`, no odd characters, known kinds only.
    fn file(&self, stream: &TcpStream, path: &str) {
        let path = path.split(['?', '#']).next().unwrap_or("/").trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        let kind = match path.rsplit('.').next() {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("wasm") => "application/wasm",
            Some("css") => "text/css; charset=utf-8",
            _ => "",
        };
        let plain = path.chars().all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c)) && !path.split('/').any(|p| p.is_empty() || p.starts_with('.'));
        match std::fs::read(self.web.join(path)) {
            Ok(bytes) if plain && !kind.is_empty() => respond(stream, "200 OK", kind, &bytes),
            _ => respond(stream, "404 Not Found", "text/plain", b"not found"),
        }
    }

    fn model_info(&self) -> Value {
        match &self.remote {
            Some(r) => {
                let r = r.borrow();
                json!({"name": r.model, "spent": r.spent, "cap": r.cap})
            }
            None => Value::Null,
        }
    }

    fn api(&mut self, call: &str, body: &str) -> Value {
        let mut view = match call {
            "list" => {
                let folder = self.folder.as_ref().map(|f| f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().to_string()));
                let list: Vec<Value> = scenarios()
                    .iter()
                    .map(|s| match &folder {
                        Some(f) if s.number == 3 => json!({"number": 3, "name": "Your folder (a copy)", "shows": format!("a throwaway copy of {f}: real writes and deletes, only in the copy; overwriting and deleting ask every time"), "json": false}),
                        _ => json!({"number": s.number, "name": s.name, "shows": s.shows, "json": s.json}),
                    })
                    .collect();
                let worlds: Vec<Value> = chat_worlds(self.folder.as_deref()).iter().map(|w| json!({"id": w.id, "name": w.name, "about": w.about, "examples": w.examples})).collect();
                json!({"scenarios": list, "chat": {"ready": self.remote.is_some(), "worlds": worlds}})
            }
            // A chat: the person's own task in a world they picked, with the real model.
            "chat" => {
                // The last scenario or chat ends here: its copy of a folder, if any, is deleted.
                (self.runner, self.chatting) = (None, false);
                let v = serde_json::from_str::<Value>(body).unwrap_or(Value::Null);
                let text = match message(&v) {
                    Ok(t) => t,
                    Err(e) => return json!({"error": e}),
                };
                let Some(remote) = self.remote.clone() else { return json!({"error": "a chat needs a model: start the server with --model"}) };
                let setup = match chat_setup(v["world"].as_str().unwrap_or(""), self.folder.as_deref()) {
                    Ok(setup) => setup,
                    Err(e) => return json!({"error": e}),
                };
                let mut config = config_for(Some(&remote.borrow()));
                config.chat = true;
                let mut runner = Runner::new(setup, config, Brain::Shared(remote)).with_task(&text).with_pace().with_stream();
                let view = runner.start();
                (self.runner, self.chatting) = (Some(runner), true);
                view
            }
            "say" => match self.runner.as_mut() {
                Some(r) if self.chatting => match message(&serde_json::from_str::<Value>(body).unwrap_or(Value::Null)) {
                    Ok(text) => r.say(&text),
                    Err(e) => json!({"error": e}),
                },
                _ => json!({"error": "no chat is open"}),
            },
            // The chat's next step, or Stop: the message ends there, and the chat goes on.
            "go" | "stop" => match self.runner.as_mut() {
                Some(r) if self.chatting && call == "go" => r.go(),
                Some(r) if self.chatting => r.stop(),
                _ => json!({"error": "no chat is open"}),
            },
            // The person starts again: the chat's world goes, a copy of a folder with it.
            "end" => {
                (self.runner, self.chatting) = (None, false);
                json!({"ended": true})
            }
            "new" => {
                // The last scenario or chat ends here: its copy of the folder, if any, is deleted.
                (self.runner, self.chatting) = (None, false);
                let number = serde_json::from_str::<Value>(body).ok().and_then(|v| v["number"].as_u64()).unwrap_or(0);
                let list = scenarios();
                let Some(s) = list.iter().find(|s| u64::from(s.number) == number) else { return json!({"error": format!("no scenario {number}")}) };
                let setup = match setup_of(s, self.folder.as_deref(), self.task.as_deref()) {
                    Ok(setup) => setup,
                    Err(e) => return json!({"error": e}),
                };
                let config = config_for(self.remote.as_ref().map(|r| r.borrow()).as_deref());
                let brain = match &self.remote {
                    Some(r) => Brain::Shared(r.clone()),
                    None => Brain::script(setup.script),
                };
                let mut runner = Runner::new(setup, config, brain);
                let view = runner.start();
                self.runner = Some(runner);
                view
            }
            "answer" | "revoke" => match self.runner.as_mut() {
                Some(r) if call == "answer" => r.answer(body),
                Some(r) => r.revoke(body),
                None => json!({"error": "no scenario is running"}),
            },
            _ => json!({"error": "unknown call"}),
        };
        // A scenario that ended lets go of its world now: a copy of a folder is deleted at once,
        // not when the next one starts or the server is stopped. A chat keeps its world for the
        // next message.
        if view["done"] == true && !self.chatting {
            self.runner = None;
        }
        view["model"] = self.model_info();
        view
    }
}

/// The person's message from a `chat` or `say` call: `{"text": ...}`, not empty, not too long.
fn message(v: &Value) -> Result<String, String> {
    let text = v["text"].as_str().unwrap_or("").trim();
    if text.is_empty() {
        return Err("say what the agent should do".into());
    }
    if text.chars().count() > MAX_MESSAGE {
        return Err(format!("a message may be at most {MAX_MESSAGE} characters"));
    }
    Ok(text.to_owned())
}
