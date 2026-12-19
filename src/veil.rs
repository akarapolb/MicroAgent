//! Checks on requests (build part 10.2): private details hidden from the model, and put back
//! before anything is typed.
//!
//! The host names the details ([`Veil::hide`]): a name, an account number. Before any request
//! goes to the model, each is replaced by a placeholder such as `[NAME_1]`, always the same one, so
//! the cached beginning of a request does not change. When the model's call carries a placeholder,
//! the real detail is put back before the call is judged, so the person sees, and the page gets,
//! the real text. A placeholder that stands for nothing given is never passed on: the call goes back
//! to the model.
//!
//! Pictures and files go to the model as they are: a veil only covers text.

use serde_json::Value;

/// The private details hidden from the model. Not kept in a snapshot: give it again on an opened
/// agent ([`crate::Agent::with_veil`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Veil {
    /// The placeholder and the detail it stands for, in the order given.
    items: Vec<(String, String)>,
}

impl Veil {
    pub fn new() -> Veil {
        Veil::default()
    }

    /// Hides `value` behind a placeholder made from `label` (`name` gives `[NAME_1]`, then
    /// `[NAME_2]` for the next name). A label shorter than three letters becomes `HIDDEN`. An empty
    /// value, or one already hidden, changes nothing.
    pub fn hide(mut self, label: &str, value: &str) -> Veil {
        let value = value.trim();
        if value.is_empty() || self.items.iter().any(|(_, v)| v == value) {
            return self;
        }
        let mut label: String = label.trim().chars().map(|c| if c.is_ascii_alphabetic() { c.to_ascii_uppercase() } else { '_' }).collect();
        label = label.trim_matches('_').to_owned();
        if label.chars().filter(char::is_ascii_alphabetic).count() < 3 {
            label = "HIDDEN".into();
        }
        let n = self.items.iter().filter(|(p, _)| p.starts_with(&format!("[{label}_")) && p[label.len() + 2..p.len() - 1].chars().all(|c| c.is_ascii_digit())).count() + 1;
        self.items.push((format!("[{label}_{n}]"), value.to_owned()));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The placeholders, in the order given: what the model may see. Never the details.
    pub fn placeholders(&self) -> Vec<&str> {
        self.items.iter().map(|(p, _)| p.as_str()).collect()
    }

    /// `text` with every hidden detail replaced by its placeholder, in one pass, so a placeholder
    /// already put in is never split by a shorter detail. The longest detail that starts at a place
    /// wins, so a name inside a longer one is not split. Case does not count: `SOMCHAI` is hidden
    /// like `Somchai`.
    pub fn cover(&self, text: &str) -> String {
        fn low(c: char) -> char {
            c.to_lowercase().next().unwrap_or(c)
        }
        let mut order: Vec<(&str, Vec<char>)> = self.items.iter().map(|(p, v)| (p.as_str(), v.chars().map(low).collect())).collect();
        order.sort_by_key(|x| std::cmp::Reverse(x.1.len()));
        let chars: Vec<char> = text.chars().collect();
        let lowered: Vec<char> = chars.iter().map(|c| low(*c)).collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            match order.iter().find(|(_, d)| !d.is_empty() && lowered[i..].starts_with(d)) {
                Some((p, d)) => {
                    out.push_str(p);
                    i += d.len();
                }
                None => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        out
    }

    /// Every string in a JSON value covered, keys left as they are.
    pub fn cover_value(&self, v: &Value) -> Value {
        map_strings(v, &mut |s| Ok(self.cover(s))).unwrap_or_else(|_: String| v.clone())
    }

    /// `text` with each placeholder replaced by its detail. An error names a placeholder that stands
    /// for nothing given (in the form `[WORD_1]`), so it never reaches a page.
    pub fn uncover(&self, text: &str) -> Result<String, String> {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some((at, len)) = next_placeholder(rest) {
            out.push_str(&rest[..at]);
            let p = &rest[at..at + len];
            match self.items.iter().find(|(q, _)| q == p) {
                Some((_, v)) => out.push_str(v),
                None => return Err(format!("{p} stands for a private detail you were not given; leave it out, or ask the person")),
            }
            rest = &rest[at + len..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Every string in a JSON value uncovered, as [`Veil::uncover`].
    pub fn uncover_value(&self, v: &Value) -> Result<Value, String> {
        map_strings(v, &mut |s| self.uncover(s))
    }

    /// `text` with the placeholders it knows put back, and any other left as it is: for the words
    /// the person reads.
    pub fn uncover_known(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (p, v) in &self.items {
            if out.contains(p.as_str()) {
                out = out.replace(p.as_str(), v);
            }
        }
        out
    }
}

/// Every string in a JSON value with its known placeholders put back.
pub(crate) fn map_known(veil: &Veil, v: &Value) -> Value {
    map_strings(v, &mut |s| Ok(veil.uncover_known(s))).unwrap_or_else(|_: String| v.clone())
}

fn map_strings(v: &Value, f: &mut impl FnMut(&str) -> Result<String, String>) -> Result<Value, String> {
    Ok(match v {
        Value::String(s) => Value::String(f(s)?),
        Value::Array(a) => Value::Array(a.iter().map(|x| map_strings(x, f)).collect::<Result<_, _>>()?),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| Ok((k.clone(), map_strings(x, f)?))).collect::<Result<_, String>>()?),
        other => other.clone(),
    })
}

/// Where the first placeholder in `text` starts, and how long it is: `[`, three or more capital
/// letters or `_`, digits, `]`. The same shape the browser refuses to type.
pub(crate) fn next_placeholder(text: &str) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_uppercase() || b[j] == b'_') {
                j += 1;
            }
            let letters = j - i - 1;
            let digits_from = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if letters >= 3 && j > digits_from && j < b.len() && b[j] == b']' {
                return Some((i, j + 1 - i));
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn details_are_hidden_the_same_way_and_put_back() {
        let v = Veil::new().hide("name", "Somchai Jaidee").hide("name", "Somchai").hide("account", "123-4-56789").hide("x", "secret").hide("name", "Somchai");
        assert_eq!(v.placeholders(), vec!["[NAME_1]", "[NAME_2]", "[ACCOUNT_1]", "[HIDDEN_1]"]);
        let text = "Dear Somchai Jaidee (Somchai), account 123-4-56789.";
        let covered = v.cover(text);
        assert_eq!(covered, "Dear [NAME_1] ([NAME_2]), account [ACCOUNT_1].");
        assert_eq!(v.cover(text), covered, "always the same");
        assert_eq!(v.uncover(&covered).unwrap(), text);
        assert!(v.uncover("Hi [EMAIL_1]").unwrap_err().contains("[EMAIL_1]"));
        assert_eq!(v.uncover("[a] [A_1] [NAME_] plain").unwrap(), "[a] [A_1] [NAME_] plain");
        assert_eq!(v.uncover_known("[NAME_2] and [EMAIL_1]"), "Somchai and [EMAIL_1]");
        let args = json!({"fields": [{"element": "e1", "text": "[NAME_1]"}], "n": 3});
        assert_eq!(v.uncover_value(&args).unwrap(), json!({"fields": [{"element": "e1", "text": "Somchai Jaidee"}], "n": 3}));
        assert_eq!(v.cover_value(&json!(["Somchai"])), json!(["[NAME_2]"]));
    }
}
