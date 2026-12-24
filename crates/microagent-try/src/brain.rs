//! The model. Offline (the default) it is a script: each scenario says what the model replies, in
//! order, so every run is the same and costs nothing. With `--model` it is a real
//! OpenAI-compatible endpoint, reached with the `curl` that ships with Windows, macOS and most
//! Linux systems, so the playground needs no HTTP library.
//!
//! The key is read from an environment variable when a request is sent. It goes to curl on its
//! standard input, never on a command line, and it is never printed, logged or stored: any text
//! that comes back is scrubbed of it before it is shown.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use microagent::Reply;
use serde_json::{json, Value};

/// A real model behind an OpenAI-compatible `chat/completions` endpoint, with a cost cap.
pub struct Remote {
    /// The full address of `chat/completions`.
    pub url: String,
    pub model: String,
    /// The environment variable that holds the key (its name, never its value).
    pub key_env: String,
    /// The most money the whole run may spend, by `price`.
    pub cap: f64,
    /// What a million input and output tokens cost.
    pub price: (f64, f64),
    /// Spent so far in this run.
    pub spent: f64,
    /// The most output tokens a reply may use, in place of what the agent asks for (800 for
    /// most steps). A model that reasons before it answers may need more.
    pub max_tokens: Option<u32>,
    /// The most seconds one model call may take (120 if not set). A model that reasons for a long
    /// time may need more.
    pub timeout: Option<u32>,
}

impl Remote {
    /// The address of `chat/completions` for a base address like `https://api.example.com/v1`.
    /// Only `https`, or `http` on this computer: a key never travels in the clear.
    pub fn endpoint(given: &str) -> Result<String, String> {
        let url = given.trim().trim_end_matches('/');
        let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"].iter().any(|p| url == *p || url.starts_with(&format!("{p}:")) || url.starts_with(&format!("{p}/")));
        if !url.starts_with("https://") && !local {
            return Err("--model must be an https:// address (or http:// on localhost), so the key is never sent in the clear".into());
        }
        if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
            return Err("--model has a space, a quote or a control character in it".into());
        }
        Ok(if url.ends_with("/chat/completions") { url.to_owned() } else { format!("{url}/chat/completions") })
    }

    fn scrub(&self, text: &str, key: &str) -> String {
        let mut t = if key.is_empty() { text.to_owned() } else { text.replace(key, "[key]") };
        if t.chars().count() > 300 {
            t = t.chars().take(300).collect::<String>() + "...";
        }
        t
    }

    /// One request: the system text and the prompt, as the agent wrote them. The whole reply
    /// comes at once.
    pub fn ask(&mut self, system: &str, prompt: &str, max_tokens: u32) -> Result<Reply, String> {
        let call = self.start(system, prompt, max_tokens, false)?;
        self.finish(call)
    }

    /// Sends a request and returns at once; `finish` waits for the reply. With `stream` the model
    /// is asked to send its reply as it writes it, so `Call::so_far` grows; a model that cannot
    /// stream answers at once, as with `ask`.
    pub fn start(&mut self, system: &str, prompt: &str, max_tokens: u32, stream: bool) -> Result<Call, String> {
        let max_tokens = self.max_tokens.unwrap_or(max_tokens);
        if self.spent >= self.cap {
            return Err(format!("the cost cap ({}) is reached: no more model calls", self.cap));
        }
        let key = std::env::var(&self.key_env).map_err(|_| format!("put the key in the environment variable {} (it is read there, never printed)", self.key_env))?;
        if key.trim().is_empty() || key.chars().any(|c| c.is_control()) {
            return Err(format!("the key in {} is empty or has a control character in it", self.key_env));
        }
        let mut body = json!({
            "model": self.model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}],
            "max_tokens": max_tokens,
        });
        if stream {
            // The token use comes in the last part: without it the cap could not be kept.
            body["stream"] = json!(true);
            body["stream_options"] = json!({"include_usage": true});
        }
        // curl reads its whole configuration, key and body included, from standard input.
        let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let timeout = self.timeout.unwrap_or(120);
        let config = format!(
            "url = {}\nheader = {}\nheader = \"Content-Type: application/json\"\ndata-binary = {}\nsilent\nshow-error\nno-buffer\nmax-time = {timeout}\n",
            quote(&self.url),
            quote(&format!("Authorization: Bearer {}", key.trim())),
            quote(&body.to_string())
        );
        let mut child = Command::new("curl").args(["--config", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start curl: {e}"))?;
        if let Some(mut input) = child.stdin.take() {
            if let Err(e) = input.write_all(config.as_bytes()) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not talk to curl: {e}"));
            }
        }
        let out = child.stdout.take().expect("piped");
        let shared = Arc::new(Mutex::new(Partial::default()));
        let s2 = shared.clone();
        let reader = std::thread::spawn(move || read_reply(out, &s2));
        let guess = (system.len() + prompt.len()) as u64 / 2;
        Ok(Call { child, shared, reader: Some(reader), key: key.trim().to_owned(), max_tokens, timeout, input_guess: guess })
    }

    /// Waits for the reply of a call `start` sent, and counts what it cost.
    pub fn finish(&mut self, mut call: Call) -> Result<Reply, String> {
        if let Some(r) = call.reader.take() {
            let _ = r.join();
        }
        let mut err = String::new();
        if let Some(mut e) = call.child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let status = call.child.wait().map_err(|e| format!("curl failed: {e}"))?;
        let (key, max_tokens, timeout) = (std::mem::take(&mut call.key), call.max_tokens, call.timeout);
        // curl's own code for "the time ran out".
        if status.code() == Some(28) {
            let unit = if timeout == 1 { "second" } else { "seconds" };
            return Err(format!("the model did not answer within {timeout} {unit}: it may still be reasoning. Start again with a larger --timeout (such as 300), or try again"));
        }
        if !status.success() {
            return Err(self.scrub(&format!("curl failed: {err}"), &key));
        }
        let p = std::mem::take(&mut *call.shared.lock().unwrap());
        let v: Value = if p.sse {
            if let Some(e) = p.error {
                return Err(self.scrub(&format!("the endpoint said: {e}"), &key));
            }
            let mut v = json!({"choices": [{"message": {"role": "assistant", "content": p.text}}]});
            if let Some(u) = p.usage {
                v["usage"] = u;
            }
            v
        } else {
            serde_json::from_str(&p.body).map_err(|_| self.scrub(&format!("the endpoint did not answer with JSON: {}", p.body), &key))?
        };
        if v.get("error").is_some() {
            return Err(self.scrub(&format!("the endpoint said: {}", v["error"]), &key));
        }
        let reply = Reply::from_openai(&v).map_err(|e| self.scrub(&e, &key))?;
        let Some(u) = reply.usage else {
            // Without a count there is no way to keep the cap: stop rather than spend blind.
            self.spent = self.cap;
            return Err("the endpoint reported no token use, so the cost cap cannot be kept: stopping".into());
        };
        // Cached input is counted at the full input price: the cap errs on the side of spending less.
        self.count(u.input, u.output);
        // Nothing to show for every token allowed: the model most likely spent them reasoning.
        if reply.text.trim().is_empty() && u.output >= u64::from(max_tokens) {
            return Err(format!("the model's reply was empty after it used all {max_tokens} output tokens: it may reason before it answers. Start again with a larger --max-tokens (such as 4000), or turn the model's reasoning off"));
        }
        Ok(reply)
    }

    /// Ends a call now, when the person presses Stop. The model may have spent tokens that are
    /// never reported, so the most it could have cost is counted: every output token allowed,
    /// and the input at about two characters a token.
    pub fn cancel(&mut self, mut call: Call) {
        let _ = call.child.kill();
        let _ = call.child.wait();
        if let Some(r) = call.reader.take() {
            let _ = r.join();
        }
        let reported = call.shared.lock().unwrap().usage.take();
        let (i, o) = match reported {
            Some(u) => (u["prompt_tokens"].as_u64().unwrap_or(call.input_guess), u["completion_tokens"].as_u64().unwrap_or(u64::from(call.max_tokens))),
            None => (call.input_guess, u64::from(call.max_tokens)),
        };
        self.count(i, o);
    }

    fn count(&mut self, input: u64, output: u64) {
        self.spent += input as f64 * self.price.0 / 1e6 + output as f64 * self.price.1 / 1e6;
        // Never a panic over a closed output: the cost is kept either way.
        let _ = writeln!(std::io::stdout(), "            (model cost so far: {:.4} of the cap {})", self.spent, self.cap);
    }
}

/// What has come back of a call so far.
#[derive(Default)]
struct Partial {
    /// The reply came as a stream of `data:` events.
    sse: bool,
    /// The text of the reply so far, from a stream.
    text: String,
    /// The whole body, from a model that did not stream.
    body: String,
    usage: Option<Value>,
    error: Option<Value>,
    done: bool,
}

/// Reads curl's output as it comes: a stream of events, or one JSON body.
fn read_reply(out: impl Read, shared: &Mutex<Partial>) {
    let mut lines = BufReader::new(out);
    let mut first = true;
    loop {
        let mut line = String::new();
        match lines.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let mut p = shared.lock().unwrap();
        if first && !line.trim().is_empty() {
            first = false;
            p.sse = line.starts_with("data:");
        }
        if !p.sse {
            p.body.push_str(&line);
            continue;
        }
        let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(data) else { continue }; // `[DONE]` too
        if let Some(e) = v.get("error") {
            p.error = Some(e.clone());
        }
        if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
            p.text.push_str(t);
        }
        if v.get("usage").is_some_and(|u| !u.is_null()) {
            p.usage = Some(v["usage"].clone());
        }
    }
    shared.lock().unwrap().done = true;
}

/// A model call under way: see `Remote::start`.
pub struct Call {
    child: Child,
    shared: Arc<Mutex<Partial>>,
    reader: Option<JoinHandle<()>>,
    key: String,
    max_tokens: u32,
    timeout: u32,
    input_guess: u64,
}

impl Call {
    /// The reply's text so far (empty from a model that does not stream, until it is done).
    pub fn so_far(&self) -> String {
        self.shared.lock().unwrap().text.clone()
    }

    pub fn is_done(&self) -> bool {
        self.shared.lock().unwrap().done
    }

    /// Waits up to `most` for the reply to be in; says whether it is.
    pub fn wait(&self, most: Duration) -> bool {
        let begun = Instant::now();
        while !self.is_done() {
            if begun.elapsed() >= most {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }
}

impl Drop for Call {
    /// A call dropped before its end is ended, so no curl is left behind.
    fn drop(&mut self) {
        if self.reader.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Who plays the model in a scenario.
pub enum Brain<'a> {
    Script(VecDeque<String>),
    Remote(&'a mut Remote),
    /// The same model for one scenario after another, with one cap: the local server's.
    Shared(Rc<RefCell<Remote>>),
}

/// A model call `Brain::start` sent: a script's reply is in at once.
pub enum Pending {
    Ready(Result<Reply, String>),
    Live(Call),
}

impl Pending {
    pub fn so_far(&self) -> String {
        match self {
            Pending::Ready(Ok(r)) => r.text.clone(),
            Pending::Ready(Err(_)) => String::new(),
            Pending::Live(c) => c.so_far(),
        }
    }

    /// Waits up to `most` for the reply; says whether it is in.
    pub fn wait(&self, most: Duration) -> bool {
        match self {
            Pending::Ready(_) => true,
            Pending::Live(c) => c.wait(most),
        }
    }
}

impl Brain<'_> {
    pub fn script(replies: &[&str]) -> Brain<'static> {
        Brain::Script(replies.iter().map(|s| s.to_string()).collect())
    }

    /// The model's reply to one request.
    pub fn answer(&mut self, system: &str, prompt: &str, max_tokens: u32) -> Result<Reply, String> {
        let p = self.start(system, prompt, max_tokens, false);
        self.finish(p)
    }

    /// Sends a request and returns at once (see `Remote::start`).
    pub fn start(&mut self, system: &str, prompt: &str, max_tokens: u32, stream: bool) -> Pending {
        let live = match self {
            Brain::Script(list) => return Pending::Ready(Ok(Reply::text(&list.pop_front().unwrap_or_else(|| r#"{"final":"The script ran out."}"#.into())))),
            Brain::Remote(r) => r.start(system, prompt, max_tokens, stream),
            Brain::Shared(r) => r.borrow_mut().start(system, prompt, max_tokens, stream),
        };
        live.map_or_else(|e| Pending::Ready(Err(e)), Pending::Live)
    }

    pub fn finish(&mut self, p: Pending) -> Result<Reply, String> {
        match (p, self) {
            (Pending::Ready(r), _) => r,
            (Pending::Live(c), Brain::Remote(r)) => r.finish(c),
            (Pending::Live(c), Brain::Shared(r)) => r.borrow_mut().finish(c),
            (Pending::Live(_), Brain::Script(_)) => Err("a script has no call under way".into()),
        }
    }

    /// Ends a call now (see `Remote::cancel`).
    pub fn cancel(&mut self, p: Pending) {
        match (p, self) {
            (Pending::Live(c), Brain::Remote(r)) => r.cancel(c),
            (Pending::Live(c), Brain::Shared(r)) => r.borrow_mut().cancel(c),
            _ => {}
        }
    }
}
