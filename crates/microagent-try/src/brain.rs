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
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;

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

    /// One request: the system text and the prompt, as the agent wrote them.
    pub fn ask(&mut self, system: &str, prompt: &str, max_tokens: u32) -> Result<Reply, String> {
        let max_tokens = self.max_tokens.unwrap_or(max_tokens);
        if self.spent >= self.cap {
            return Err(format!("the cost cap ({}) is reached: no more model calls", self.cap));
        }
        let key = std::env::var(&self.key_env).map_err(|_| format!("put the key in the environment variable {} (it is read there, never printed)", self.key_env))?;
        if key.trim().is_empty() || key.chars().any(|c| c.is_control()) {
            return Err(format!("the key in {} is empty or has a control character in it", self.key_env));
        }
        let body = json!({
            "model": self.model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}],
            "max_tokens": max_tokens,
        });
        // curl reads its whole configuration, key and body included, from standard input.
        let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let timeout = self.timeout.unwrap_or(120);
        let config = format!(
            "url = {}\nheader = {}\nheader = \"Content-Type: application/json\"\ndata-binary = {}\nsilent\nshow-error\nmax-time = {timeout}\n",
            quote(&self.url),
            quote(&format!("Authorization: Bearer {}", key.trim())),
            quote(&body.to_string())
        );
        let mut child = Command::new("curl").args(["--config", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start curl: {e}"))?;
        if let Some(mut input) = child.stdin.take() {
            input.write_all(config.as_bytes()).map_err(|e| format!("could not talk to curl: {e}"))?;
        }
        let out = child.wait_with_output().map_err(|e| format!("curl failed: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        // curl's own code for "the time ran out".
        if out.status.code() == Some(28) {
            let unit = if timeout == 1 { "second" } else { "seconds" };
            return Err(format!("the model did not answer within {timeout} {unit}: it may still be reasoning. Start again with a larger --timeout (such as 300), or try again"));
        }
        if !out.status.success() {
            return Err(self.scrub(&format!("curl failed: {}", String::from_utf8_lossy(&out.stderr)), &key));
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| self.scrub(&format!("the endpoint did not answer with JSON: {text}"), &key))?;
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
        self.spent += u.input as f64 * self.price.0 / 1e6 + u.output as f64 * self.price.1 / 1e6;
        // Never a panic over a closed output: the cost is kept either way.
        let _ = writeln!(std::io::stdout(), "            (model cost so far: {:.4} of the cap {})", self.spent, self.cap);
        // Nothing to show for every token allowed: the model most likely spent them reasoning.
        if reply.text.trim().is_empty() && u.output >= u64::from(max_tokens) {
            return Err(format!("the model's reply was empty after it used all {max_tokens} output tokens: it may reason before it answers. Start again with a larger --max-tokens (such as 4000), or turn the model's reasoning off"));
        }
        Ok(reply)
    }
}

/// Who plays the model in a scenario.
pub enum Brain<'a> {
    Script(VecDeque<String>),
    Remote(&'a mut Remote),
    /// The same model for one scenario after another, with one cap: the local server's.
    Shared(Rc<RefCell<Remote>>),
}

impl Brain<'_> {
    pub fn script(replies: &[&str]) -> Brain<'static> {
        Brain::Script(replies.iter().map(|s| s.to_string()).collect())
    }

    /// The model's reply to one request.
    pub fn answer(&mut self, system: &str, prompt: &str, max_tokens: u32) -> Result<Reply, String> {
        match self {
            Brain::Script(list) => Ok(Reply::text(&list.pop_front().unwrap_or_else(|| r#"{"final":"The script ran out."}"#.into()))),
            Brain::Remote(r) => r.ask(system, prompt, max_tokens),
            Brain::Shared(r) => r.borrow_mut().ask(system, prompt, max_tokens),
        }
    }
}
