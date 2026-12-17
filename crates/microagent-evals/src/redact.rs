//! Leaving secrets out of a recording: the words a task names as secret, and anything that looks
//! like a card number, a key, a token or a password, wherever it appears.

use serde_json::Value;

/// What a secret is replaced with. Not a placeholder like `[SECRET_1]`, which the browser refuses
/// to type, so a replay meets the same rules the recorded run met.
pub const LEFT_OUT: &str = "•••";

/// Takes secrets out of text.
#[derive(Clone, Debug, Default)]
pub struct Redactor {
    secrets: Vec<String>,
}

impl Redactor {
    /// Leaves out only what looks like a secret.
    pub fn new() -> Redactor {
        Redactor::default()
    }

    /// Also leaves out these exact words, such as a password the task text gives.
    pub fn secret(mut self, words: &str) -> Redactor {
        let w = words.trim();
        if w.len() >= 3 && !self.secrets.iter().any(|s| s == w) {
            self.secrets.push(w.to_owned());
            // Longest first, so a secret inside another goes with it.
            self.secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        }
        self
    }

    pub fn text(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for s in &self.secrets {
            out = out.replace(s.as_str(), LEFT_OUT);
        }
        let out = cards(&out);
        let out = keyed(&out);
        prefixed(&out)
    }

    /// Every text in a JSON value, keys left as they are.
    pub fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.text(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.value(x)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| {
                        // A value under a key that names a secret is left out whole.
                        let secret_key = matches!(k.to_lowercase().as_str(), "password" | "passcode" | "pin" | "otp" | "card" | "cvv" | "api_key" | "apikey" | "token" | "secret");
                        let v = if secret_key && x.as_str().is_some_and(|s| !s.is_empty()) { Value::String(LEFT_OUT.into()) } else { self.value(x) };
                        (k.clone(), v)
                    })
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

/// Runs of 13 to 19 digits, with single spaces or dashes between them: card and account numbers.
fn cards(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && (i == 0 || !chars[i - 1].is_alphanumeric()) {
            let mut j = i;
            let mut digits = 0;
            let mut end = i;
            while j < chars.len() {
                if chars[j].is_ascii_digit() {
                    digits += 1;
                    end = j + 1;
                    j += 1;
                } else if (chars[j] == ' ' || chars[j] == '-') && j + 1 < chars.len() && chars[j + 1].is_ascii_digit() && j > i {
                    j += 1;
                } else {
                    break;
                }
            }
            let ends_clean = end >= chars.len() || !chars[end].is_alphanumeric();
            if (13..=19).contains(&digits) && ends_clean {
                out.push_str(LEFT_OUT);
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// The word after "password", "passcode", "pin", "otp" or "รหัสผ่าน" with "is", ":" or "=".
fn keyed(text: &str) -> String {
    const KEYS: [&str; 6] = ["password", "passcode", "passwd", "pin", "otp", "รหัสผ่าน"];
    let lower = text.to_lowercase();
    if lower.len() != text.len() || !KEYS.iter().any(|k| lower.contains(k)) {
        // Lower-casing changed the length (rare letters): only the exact keys are looked for below.
        if !KEYS.iter().any(|k| text.contains(k)) {
            return text.to_owned();
        }
    }
    let mut out = String::new();
    let mut rest = text;
    'outer: while !rest.is_empty() {
        let low = rest.to_lowercase();
        let mut best: Option<(usize, usize)> = None;
        if low.len() == rest.len() {
            for k in KEYS {
                if let Some(at) = low.find(k) {
                    let before_ok = low[..at].chars().last().is_none_or(|c| !c.is_alphanumeric());
                    if before_ok && best.is_none_or(|(b, _)| at < b) {
                        best = Some((at, k.len()));
                    }
                }
            }
        }
        let Some((at, len)) = best else {
            out.push_str(rest);
            break;
        };
        let after = &rest[at + len..];
        // "is", ":" or "=" then the value, which runs to the next space, quote or comma.
        let trimmed = after.trim_start();
        let sep = if let Some(r) = trimmed.strip_prefix(':').or_else(|| trimmed.strip_prefix('=')) {
            Some(r)
        } else {
            trimmed.strip_prefix("is ").or_else(|| trimmed.strip_prefix("IS "))
        };
        out.push_str(&rest[..at + len]);
        match sep {
            Some(r) => {
                let value = r.trim_start();
                let lead = &after[..after.len() - value.len()];
                out.push_str(lead);
                let stop = value.find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == '}' || c == ')').unwrap_or(value.len());
                let word = value[..stop].trim_end_matches('.');
                if word.is_empty() || word == LEFT_OUT {
                    rest = value;
                    continue 'outer;
                }
                out.push_str(LEFT_OUT);
                rest = &value[word.len()..];
            }
            None => rest = after,
        }
    }
    out
}

/// Keys and tokens by their prefix: `sk-…`, `tok_…`, `ghp_…`, and what follows `Bearer `.
fn prefixed(text: &str) -> String {
    const PREFIXES: [&str; 5] = ["sk-", "tok_", "ghp_", "xox", "AKIA"];
    let mut out = String::new();
    let mut words = text.split_inclusive(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',');
    let mut bearer = false;
    for w in words.by_ref() {
        let core = w.trim_end_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',');
        let tail = &w[core.len()..];
        let secret = bearer && !core.is_empty() || PREFIXES.iter().any(|p| core.starts_with(p) && core.len() >= p.len() + 6);
        if secret {
            out.push_str(LEFT_OUT);
            out.push_str(tail);
        } else {
            out.push_str(w);
        }
        if !core.is_empty() {
            bearer = core == "Bearer";
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_out() {
        let r = Redactor::new().secret("Tr0ub4dor&3");
        assert_eq!(r.text("pay with 4111 1111 1111 1111 now"), "pay with ••• now");
        assert_eq!(r.text("card 4111-1111-1111-1111."), "card •••.");
        assert_eq!(r.text("sign in, password is Tr0ub4dor&3"), "sign in, password is •••");
        assert_eq!(r.text("password: hunter2, then go"), "password: •••, then go");
        assert_eq!(r.text("Session: Bearer tok_9f8e7d ok"), "Session: Bearer ••• ok");
        assert_eq!(r.text("key sk-live-abc123 failed"), "key ••• failed");
        // Ordinary numbers and words stay.
        assert_eq!(r.text("Total 1,250.00 THB on 2026-12-17, invoice INV-0042, 12 items"), "Total 1,250.00 THB on 2026-12-17, invoice INV-0042, 12 items");
        assert_eq!(r.text("Type the password yourself"), "Type the password yourself");
        let v = r.value(&serde_json::json!({"args": {"user": "sam", "password": "hunter2"}, "note": "use Tr0ub4dor&3"}));
        assert_eq!(v, serde_json::json!({"args": {"user": "sam", "password": "•••"}, "note": "use •••"}));
    }
}
