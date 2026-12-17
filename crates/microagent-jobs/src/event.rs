//! Events: something that happened outside the task, which can wake a waiting task or start a
//! job. The host notices them (a folder watcher, a mail check) and passes them in. Their text was
//! written by others, so it always counts as outside and private.

use microagent::Marks;
use serde_json::{json, Value};

/// Something that happened. The host fills it in from what it saw.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// A file appeared in a picked folder. `folder` is the folder's name as the person picked it,
    /// `path` the file as the person sees it (`Inbox/invoice-7.pdf`), and `host` its full path on
    /// the computer.
    FileArrived { folder: String, path: String, host: String },
    /// A mail came in.
    Mail { from: String, subject: String, body: String },
}

impl Event {
    pub fn file(folder: &str, path: &str, host: &str) -> Event {
        Event::FileArrived { folder: folder.to_owned(), path: path.to_owned(), host: host.to_owned() }
    }

    /// The event for a file a folder watcher saw at `host`, its full path on the computer, given
    /// the picked folders as (name, full path). `None` for a path outside them: such a file
    /// starts nothing. The path the person sees starts with the folder's name.
    pub fn arrived(folders: &[(&str, &str)], host: &str) -> Option<Event> {
        let at = crate::book::same_path(host);
        // The longest folder that holds it, if two are nested.
        let (name, root) = folders
            .iter()
            .filter(|(_, root)| {
                let root = crate::book::same_path(root);
                at.strip_prefix(&root).is_some_and(|rest| rest.starts_with('/') && rest.len() > 1 && !rest.split('/').any(|n| n == ".." || n == "."))
            })
            .max_by_key(|(_, root)| root.len())?;
        let rest = &host.replace('\\', "/")[crate::book::same_path(root).len()..];
        Some(Event::file(name, &format!("{name}{rest}"), host))
    }

    pub fn mail(from: &str, subject: &str, body: &str) -> Event {
        Event::Mail { from: from.to_owned(), subject: subject.to_owned(), body: body.to_owned() }
    }

    /// The event in words, for the model. Every part of it, the file's name included, was written
    /// by someone else.
    pub fn text(&self) -> String {
        match self {
            Event::FileArrived { path, .. } => format!("A file arrived: {path}"),
            Event::Mail { from, subject, body } => format!("A mail arrived.\nFrom: {from}\nSubject: {subject}\n\n{body}"),
        }
    }

    /// What its text is: always outside, and private, whatever the host says.
    pub fn marks(&self) -> Marks {
        Marks::both()
    }

    pub fn to_json(&self) -> Value {
        match self {
            Event::FileArrived { folder, path, host } => json!({"file": {"folder": folder, "path": path, "host": host}}),
            Event::Mail { from, subject, body } => json!({"mail": {"from": from, "subject": subject, "body": body}}),
        }
    }

    pub fn from_json(v: &Value) -> Result<Event, String> {
        let s = |x: &Value| x.as_str().map(str::to_owned);
        if let Some(f) = v.get("file") {
            if let (Some(folder), Some(path), Some(host)) = (s(&f["folder"]), s(&f["path"]), s(&f["host"])) {
                return Ok(Event::FileArrived { folder, path, host });
            }
        }
        if let Some(m) = v.get("mail") {
            if let Some(from) = s(&m["from"]) {
                return Ok(Event::Mail { from, subject: s(&m["subject"]).unwrap_or_default(), body: s(&m["body"]).unwrap_or_default() });
            }
        }
        Err("an event is {\"file\": {\"folder\", \"path\", \"host\"}} or {\"mail\": {\"from\", \"subject\", \"body\"}}".into())
    }
}

/// What a waiting task or a job listens for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Watch {
    /// A file arriving in this picked folder whose name matches `pattern` (`*` for any run of
    /// characters, `?` for one; case is ignored).
    File { folder: String, pattern: String },
    /// A mail from a sender matching `pattern`.
    Mail { from: String },
}

impl Watch {
    pub fn file(folder: &str, pattern: &str) -> Watch {
        Watch::File { folder: folder.to_owned(), pattern: if pattern.trim().is_empty() { "*".into() } else { pattern.to_owned() } }
    }

    pub fn mail(from: &str) -> Watch {
        Watch::Mail { from: if from.trim().is_empty() { "*".into() } else { from.to_owned() } }
    }

    /// Whether this event is one it listens for. A file counts only directly in the folder, not
    /// in a folder inside it.
    pub fn matches(&self, event: &Event) -> bool {
        match (self, event) {
            (Watch::File { folder, pattern }, Event::FileArrived { folder: f, path, .. }) => {
                let path = path.replace('\\', "/");
                let Some(rest) = path.strip_prefix(folder.as_str()).and_then(|r| r.strip_prefix('/')) else { return false };
                f.eq_ignore_ascii_case(folder) && !rest.is_empty() && !rest.contains('/') && glob(pattern, rest)
            }
            (Watch::Mail { from }, Event::Mail { from: f, .. }) => glob(from, f),
            _ => false,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Watch::File { folder, pattern } if pattern == "*" => format!("a file arrives in {folder}"),
            Watch::File { folder, pattern } => format!("a file named {pattern} arrives in {folder}"),
            Watch::Mail { from } => format!("a mail comes from {from}"),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Watch::File { folder, pattern } => json!({"file": {"folder": folder, "match": pattern}}),
            Watch::Mail { from } => json!({"mail": {"from": from}}),
        }
    }

    pub fn from_json(v: &Value) -> Result<Watch, String> {
        if let Some(f) = v.get("file") {
            let folder = f["folder"].as_str().filter(|s| !s.trim().is_empty()).ok_or("a file watch names its folder")?;
            return Ok(Watch::file(folder, f["match"].as_str().unwrap_or("*")));
        }
        if let Some(m) = v.get("mail") {
            return Ok(Watch::mail(m["from"].as_str().unwrap_or("*")));
        }
        Err("a watch is {\"file\": {\"folder\", \"match\"}} or {\"mail\": {\"from\"}}".into())
    }
}

/// `*` matches any run of characters, `?` one; case is ignored.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert!(glob("*.pdf", "Invoice-7.PDF"));
        assert!(glob("inv*-?.pdf", "invoice-7.pdf"));
        assert!(!glob("*.pdf", "notes.txt"));
        assert!(glob("*", ""));
        assert!(glob("*@acme.test", "ann@acme.test"));
        assert!(!glob("*@acme.test", "ann@acme.test.evil"));
    }

    #[test]
    fn a_file_counts_only_directly_in_its_folder() {
        let w = Watch::file("Inbox", "*.pdf");
        assert!(w.matches(&Event::file("Inbox", "Inbox/a.pdf", "/h/Inbox/a.pdf")));
        assert!(!w.matches(&Event::file("Inbox", "Inbox/old/a.pdf", "/h/Inbox/old/a.pdf")));
        assert!(!w.matches(&Event::file("Other", "Other/a.pdf", "/h/Other/a.pdf")));
        assert!(!w.matches(&Event::mail("a@b", "a.pdf", "")));
        let picked = [("Inbox", "C:\\Users\\dana\\Inbox"), ("Old", "C:/Users/dana/Inbox/Old")];
        assert_eq!(Event::arrived(&picked, "C:\\Users\\dana\\Inbox\\a.pdf"), Some(Event::file("Inbox", "Inbox/a.pdf", "C:\\Users\\dana\\Inbox\\a.pdf")));
        assert_eq!(Event::arrived(&picked, "c:/users/dana/inbox/old/b.pdf").map(|e| e.text()), Some("A file arrived: Old/b.pdf".into()));
        assert_eq!(Event::arrived(&picked, "C:/Users/dana/Inboxes/a.pdf"), None);
        assert_eq!(Event::arrived(&picked, "C:/Users/dana/Inbox/../secret.txt"), None);
        assert_eq!(Event::arrived(&picked, "C:/Users/dana/Inbox"), None);
        let e = Event::mail("a@b", "hi", "there");
        assert_eq!(Event::from_json(&e.to_json()), Ok(e));
        assert_eq!(Watch::from_json(&w.to_json()), Ok(w));
    }
}
