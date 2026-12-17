//! The folders the person picked, and the paths in them. Plain text work with no file system, so
//! it runs anywhere, WebAssembly included: `/` and `\` both separate, and a folder with a drive
//! letter or a `\\server\share` start compares its names as Windows does, without case.

/// The longest path the model may give.
pub const MAX_PATH: usize = 1024;

/// A folder the person picked. The model names it by `name`; the driver works on `path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// The name the model uses: `Documents` in `Documents/report.txt`.
    pub name: String,
    /// Where it is on the computer, as the host gave it, with `/` between names and no `/` at the
    /// end: `C:/Users/dana/Documents`. The host should give it with links already followed.
    pub path: String,
    windows: bool,
}

impl Folder {
    /// A folder the person picked: the name the model will use, and where it is.
    pub fn new(name: &str, path: &str) -> Folder {
        let path = host_form(path);
        let windows = is_windows(&path);
        Folder { name: name.trim().to_owned(), path, windows }
    }

    /// Whether the folder's names compare without case, as on Windows.
    pub fn windows(&self) -> bool {
        self.windows
    }
}

fn is_windows(p: &str) -> bool {
    let b = p.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || p.starts_with("//")
}

/// A path as the host writes it, in one form: `/` between names, no doubled `/`, no `/` at the end,
/// and without the `\\?\` that Windows puts before a path whose links were followed.
pub fn host_form(p: &str) -> String {
    let mut p = p.trim().replace('\\', "/");
    if let Some(rest) = p.strip_prefix("//?/UNC/") {
        p = format!("//{rest}");
    } else if let Some(rest) = p.strip_prefix("//?/") {
        p = rest.to_owned();
    }
    let unc = p.starts_with("//");
    let mut out = String::new();
    let mut last_slash = false;
    for c in p.chars() {
        if c == '/' {
            if last_slash {
                continue;
            }
            last_slash = true;
        } else {
            last_slash = false;
        }
        out.push(c);
    }
    if unc {
        out.insert(0, '/');
    }
    while out.len() > 1 && out.ends_with('/') && !(out.len() == 3 && out.as_bytes()[1] == b':') {
        out.pop();
    }
    out
}

fn names(p: &str) -> Vec<&str> {
    p.split('/').filter(|n| !n.is_empty()).collect()
}

fn same_name(a: &str, b: &str, windows: bool) -> bool {
    if windows {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

/// Where `path` (a host path, as a driver reports one) is among the folders: the folder, and the
/// names after it. `None` when it is in none of them. The deepest folder wins when they nest.
pub fn inside(path: &str, folders: &[Folder]) -> Option<(usize, Vec<String>)> {
    let p = host_form(path);
    let pn = names(&p);
    let mut best: Option<(usize, usize)> = None;
    for (i, f) in folders.iter().enumerate() {
        // A root and its path must agree on how they start: "/x" is not "C:/x".
        if p.starts_with('/') != f.path.starts_with('/') || p.starts_with("//") != f.path.starts_with("//") {
            continue;
        }
        let fn_ = names(&f.path);
        if fn_.len() <= pn.len() && fn_.iter().zip(&pn).all(|(a, b)| same_name(a, b, f.windows)) && best.is_none_or(|(_, n)| fn_.len() > n) {
            best = Some((i, fn_.len()));
        }
    }
    best.map(|(i, n)| (i, pn[n..].iter().map(|s| (*s).to_owned()).collect()))
}

/// A path the model gave, checked and put in its one form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    /// Which picked folder it is in.
    pub folder: usize,
    /// The names after the folder; empty for the folder itself.
    pub names: Vec<String>,
    /// As the model and the person see it: `Documents/notes/a.txt`.
    pub shown: String,
    /// As the driver opens it: `C:/Users/dana/Documents/notes/a.txt`. Never has `..` in it.
    pub host: String,
}

impl Located {
    pub(crate) fn new(folder: usize, names: Vec<String>, folders: &[Folder]) -> Located {
        let f = &folders[folder];
        let shown = if names.is_empty() { f.name.clone() } else { format!("{}/{}", f.name, names.join("/")) };
        let host = if names.is_empty() { f.path.clone() } else if f.path.ends_with('/') { format!("{}{}", f.path, names.join("/")) } else { format!("{}/{}", f.path, names.join("/")) };
        Located { folder, names, shown, host }
    }

    /// The last name: the file's own.
    pub fn file_name(&self) -> &str {
        self.names.last().map_or("", String::as_str)
    }
}

const RESERVED: &[&str] = &["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9"];

fn check_name(n: &str, windows: bool) -> Result<(), String> {
    if n.contains(':') {
        return Err(format!("\"{n}\" has a colon: a name in a path may not (it could name a drive or a hidden stream)"));
    }
    if windows {
        if n.ends_with('.') || n.ends_with(' ') {
            return Err(format!("\"{n}\" ends with a dot or a space, which Windows drops, so it would name another file"));
        }
        if n.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
            return Err(format!("\"{n}\" has a character Windows does not allow in a name"));
        }
        let stem = n.split('.').next().unwrap_or("").to_lowercase();
        if RESERVED.contains(&stem.trim_end()) {
            return Err(format!("\"{n}\" is a device name on Windows, not a file"));
        }
    }
    Ok(())
}

/// Checks a path the model gave, by its text alone, and puts it in its one form. It must name a
/// picked folder first (`Documents/a.txt`), or be a full path inside one. `..` may step back only
/// within the folder; a `~`, a drive with no `/` after it, and a device path are refused.
///
/// This is the first of two checks. The second is on where the path really leads once links are
/// followed, which only the driver can know: see the facts `real`.
pub fn locate(given: &str, folders: &[Folder]) -> Result<Located, String> {
    let names_list = || folders.iter().map(|f| format!("\"{}\"", f.name)).collect::<Vec<_>>().join(", ");
    let g = given.trim();
    if g.is_empty() {
        return Err(format!("the path is empty; start it with a picked folder: {}", names_list()));
    }
    if g.len() > MAX_PATH {
        return Err(format!("the path is longer than {MAX_PATH} characters"));
    }
    if g.chars().any(char::is_control) {
        return Err("the path has a control character in it".into());
    }
    let p = g.replace('\\', "/");
    if p.starts_with("//?/") || p.starts_with("//./") {
        return Err("device paths (\\\\?\\ and \\\\.\\) are not allowed; give a path inside a picked folder".into());
    }
    if p.starts_with('~') {
        return Err("~ is not expanded; give a path inside a picked folder".into());
    }
    let b = p.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if drive && b.get(2) != Some(&b'/') {
        return Err("a drive with no \\ after it (like C:notes) is not allowed; give a full path".into());
    }
    let (folder, rest): (usize, Vec<String>) = if p.starts_with('/') || drive {
        // A full path: only inside a picked folder, compared name by name, before any `..`.
        let raw = host_form(&p);
        let raw_names = names(&raw);
        let mut found = None;
        for (i, f) in folders.iter().enumerate() {
            if raw.starts_with('/') != f.path.starts_with('/') || raw.starts_with("//") != f.path.starts_with("//") {
                continue;
            }
            let fn_ = names(&f.path);
            if fn_.len() <= raw_names.len() && fn_.iter().zip(&raw_names).all(|(a, b)| same_name(a, b, f.windows)) && found.is_none_or(|(_, n)| fn_.len() > n) {
                found = Some((i, fn_.len()));
            }
        }
        let (i, n) = found.ok_or_else(|| format!("{g} is outside the folders the person picked ({})", names_list()))?;
        (i, raw_names[n..].iter().map(|s| (*s).to_owned()).collect())
    } else {
        let all: Vec<&str> = names(&p);
        let first = all.first().copied().unwrap_or("");
        let i = folders.iter().position(|f| same_name(&f.name, first, true)).ok_or_else(|| format!("start the path with a picked folder: {}", names_list()))?;
        (i, all[1..].iter().map(|s| (*s).to_owned()).collect())
    };
    let windows = folders[folder].windows;
    let mut out: Vec<String> = Vec::new();
    for n in rest {
        match n.as_str() {
            "." => {}
            ".." => {
                if out.pop().is_none() {
                    return Err(format!("{g} leads outside the folder \"{}\"", folders[folder].name));
                }
            }
            _ => {
                check_name(&n, windows)?;
                out.push(n);
            }
        }
    }
    Ok(Located::new(folder, out, folders))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picked() -> Vec<Folder> {
        vec![Folder::new("Docs", "C:\\Users\\dana\\Documents\\"), Folder::new("site", "/home/dana/site")]
    }

    #[test]
    fn host_paths_have_one_form() {
        assert_eq!(host_form("C:\\Users\\dana\\\\Docs\\"), "C:/Users/dana/Docs");
        assert_eq!(host_form("\\\\?\\C:\\Users"), "C:/Users");
        assert_eq!(host_form("\\\\?\\UNC\\server\\share\\x"), "//server/share/x");
        assert_eq!(host_form("C:\\"), "C:/");
        assert_eq!(host_form("/"), "/");
    }

    #[test]
    fn names_and_full_paths_find_their_folder() {
        let f = picked();
        let a = locate("Docs/notes/a.txt", &f).unwrap();
        assert_eq!((a.folder, a.shown.as_str(), a.host.as_str()), (0, "Docs/notes/a.txt", "C:/Users/dana/Documents/notes/a.txt"));
        let b = locate("c:\\users\\DANA\\documents\\notes\\.\\a.txt", &f).unwrap();
        assert_eq!(b.shown, "Docs/notes/a.txt", "Windows names compare without case");
        let c = locate("/home/dana/site/index.html", &f).unwrap();
        assert_eq!(c.shown, "site/index.html");
        assert!(locate("/home/dana/Site/index.html", &f).is_err(), "elsewhere, case counts");
        assert_eq!(locate("docs", &f).unwrap().names, Vec::<String>::new());
        assert_eq!(locate("Docs/a/../b.txt", &f).unwrap().shown, "Docs/b.txt");
    }

    #[test]
    fn paths_that_lead_out_are_refused() {
        let f = picked();
        for bad in ["Docs/../secret.txt", "Docs/a/../../x", "../Docs/a", "/etc/passwd", "C:/Users/dana/Desktop/a.txt", "C:/Users/dana/Documents2/a", "C:notes.txt", "\\\\?\\C:\\Users\\dana\\Documents\\a", "~/a", "Other/a.txt", "", "Docs/a.txt:hidden", "Docs/a.txt.", "Docs/con.txt", "Docs/a\u{0}b"] {
            assert!(locate(bad, &f).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn real_paths_are_checked_against_the_folders() {
        let f = picked();
        assert_eq!(inside("\\\\?\\C:\\Users\\dana\\Documents\\x\\y", &f), Some((0, vec!["x".into(), "y".into()])));
        assert_eq!(inside("C:/Users/dana/Documents", &f), Some((0, vec![])));
        assert_eq!(inside("C:/Users/dana/Desktop/y", &f), None);
        assert_eq!(inside("/home/dana/site2", &f), None);
    }
}
