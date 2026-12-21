//! A real folder, in a throwaway copy. `--folder PATH` copies the folder into a new folder under
//! the system's temporary folder, and scenario 3 works there with real files: the writes,
//! overwrites and deletes really happen, but only to the copy. The person's own folder is read
//! once, to copy it, and never written. The copy is deleted when the scenario ends, after the
//! last line says what changed in it; one left by a run that was stopped (Ctrl+C) is deleted by
//! the next run, after 12 hours.
//!
//! What is not copied: links (so nothing in the copy leads outside it), files that may hold
//! passwords or keys (by their names, as `microagent-files` judges them), `.git`, `node_modules`
//! and `target`, and anything past the limits below.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use microagent::{ToolCall, ToolOutput};
use microagent_files::{apply_edit, holds_secrets, host_form, MAX_SEARCH};
use serde_json::{json, Value};

use crate::drive::World;

/// The most files copied.
pub const MAX_FILES: usize = 300;
/// The most bytes copied, all files together.
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// The start of every copy's folder name in the temporary folder.
const PREFIX: &str = "microagent-try-copy-";
/// A copy older than this was left by a run that was stopped (Ctrl+C) before its end.
const STALE: std::time::Duration = std::time::Duration::from_secs(12 * 60 * 60);

/// Deletes copies that stopped runs left behind.
fn sweep() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else { return };
    for e in entries.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > STALE);
        if old && e.file_name().to_string_lossy().starts_with(PREFIX) && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Folders never copied.
const SKIPPED: &[&str] = &[".git", "node_modules", "target"];

/// The copy: where it is, what was in it at the start, and what was left out.
pub struct Sandbox {
    /// The folder that holds the copy; deleted when the sandbox is dropped.
    root: PathBuf,
    /// The copy itself, in the form `microagent-files` uses (`C:/.../Notes`).
    pub folder: String,
    /// The name the model uses for it: the original folder's own name.
    pub name: String,
    /// Each file at the start, by its path inside the folder: its size and a fingerprint.
    start: BTreeMap<String, (u64, u64)>,
    /// What was left out, one line each.
    pub left_out: Vec<String>,
}

fn print_of(bytes: &[u8]) -> u64 {
    // FNV-1a: only to see whether a file changed.
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// Every file under `dir`, by its path inside it, with forward slashes. Links are not followed.
fn files_under(dir: &Path) -> BTreeMap<String, (u64, u64)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((d, prefix)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
            if meta.is_dir() {
                stack.push((e.path(), rel));
            } else if meta.is_file() {
                let print = fs::read(e.path()).map(|b| print_of(&b)).unwrap_or(0);
                out.insert(rel, (meta.len(), print));
            }
        }
    }
    out
}

/// A path in the form `microagent-files` compares: forward slashes, no `\\?\`.
fn real_form(p: &Path) -> String {
    host_form(&p.to_string_lossy())
}

impl Sandbox {
    /// Copies `source` into a new folder under the system's temporary folder.
    pub fn copy_of(source: &Path) -> Result<Sandbox, String> {
        let meta = fs::metadata(source).map_err(|e| format!("cannot open {}: {e}", source.display()))?;
        if !meta.is_dir() {
            return Err(format!("{} is not a folder", source.display()));
        }
        let name: String = source.canonicalize().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_default().chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).collect();
        let name = if name.trim().is_empty() { "Folder".to_owned() } else { name.trim().to_owned() };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        sweep();
        let root = std::env::temp_dir().join(format!("{PREFIX}{}-{stamp}", std::process::id()));
        let copy = root.join(&name);
        fs::create_dir_all(&copy).map_err(|e| format!("cannot make the copy: {e}"))?;
        // The copy's real path, so the extension's "where does it really lead" check matches it.
        let copy = copy.canonicalize().map_err(|e| format!("cannot open the copy: {e}"))?;
        let mut sandbox = Sandbox { root, folder: real_form(&copy), name, start: BTreeMap::new(), left_out: Vec::new() };
        let (mut files, mut bytes) = (0usize, 0u64);
        let mut stack = vec![(source.to_path_buf(), copy.clone(), String::new())];
        while let Some((from, to, prefix)) = stack.pop() {
            let entries = fs::read_dir(&from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
                let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
                if meta.file_type().is_symlink() {
                    sandbox.left_out.push(format!("{rel} (a link)"));
                } else if meta.is_dir() {
                    if SKIPPED.contains(&name.as_str()) {
                        sandbox.left_out.push(format!("{rel}/"));
                        continue;
                    }
                    fs::create_dir_all(to.join(&name)).map_err(|e| format!("cannot copy {rel}: {e}"))?;
                    stack.push((e.path(), to.join(&name), rel));
                } else if meta.is_file() {
                    if holds_secrets(&rel) {
                        sandbox.left_out.push(format!("{rel} (may hold secrets)"));
                    } else if files >= MAX_FILES || bytes + meta.len() > MAX_BYTES {
                        sandbox.left_out.push(format!("{rel} (past the limit of {MAX_FILES} files, {} MB)", MAX_BYTES / 1024 / 1024));
                    } else {
                        fs::copy(e.path(), to.join(&name)).map_err(|e| format!("cannot copy {rel}: {e}"))?;
                        files += 1;
                        bytes += meta.len();
                    }
                }
            }
        }
        sandbox.start = files_under(&copy);
        Ok(sandbox)
    }

    /// The files at the start, by their path inside the folder.
    pub fn files_at_start(&self) -> Vec<String> {
        self.start.keys().cloned().collect()
    }

    /// What changed in the copy since it was made, in one line.
    pub fn changes(&self) -> String {
        let now = files_under(Path::new(&self.folder));
        let made: Vec<&str> = now.keys().filter(|k| !self.start.contains_key(*k)).map(String::as_str).collect();
        let changed: Vec<&str> = now.iter().filter(|(k, v)| self.start.get(*k).is_some_and(|s| s != *v)).map(|(k, _)| k.as_str()).collect();
        let gone: Vec<&str> = self.start.keys().filter(|k| !now.contains_key(*k)).map(String::as_str).collect();
        let parts: Vec<String> = [("made", made), ("changed", changed), ("deleted", gone)].into_iter().filter(|(_, v)| !v.is_empty()).map(|(what, v)| format!("{what} {}", v.join(", "))).collect();
        if parts.is_empty() {
            return "nothing changed in the copy. Your own folder was not touched".into();
        }
        format!("in the copy: {}. Your own folder was not touched", parts.join("; "))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The copy as the host's driver sees it: real files, the facts `microagent-files` reads before
/// each call, and the calls carried out.
pub struct RealFolder {
    pub sandbox: Sandbox,
    /// The version each path had when its facts were last given: a file changed since then is
    /// not written (the judge decided on the old one).
    inspected: BTreeMap<String, String>,
}

impl RealFolder {
    pub fn new(sandbox: Sandbox) -> RealFolder {
        RealFolder { sandbox, inspected: BTreeMap::new() }
    }

    /// Whether `host` is inside the copy. The extension already refuses any other path; this is
    /// the driver's own second check.
    fn inside(&self, host: &str) -> bool {
        let root = self.sandbox.folder.to_lowercase();
        let h = host_form(host).to_lowercase();
        !h.split('/').any(|p| p == "..") && (h == root || h.starts_with(&format!("{root}/")))
    }
}

fn version(meta: &fs::Metadata) -> String {
    let t = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{t}-{}", meta.len())
}

/// Where a path really leads: the nearest part of it that exists, followed through any link.
fn real_of(p: &Path) -> String {
    let mut rest = Vec::new();
    let mut at = p.to_path_buf();
    loop {
        if let Ok(r) = at.canonicalize() {
            let mut r = r;
            for name in rest.iter().rev() {
                r = r.join(name);
            }
            return real_form(&r);
        }
        match (at.file_name().map(|n| n.to_owned()), at.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                at = parent.to_path_buf();
            }
            _ => return real_form(p),
        }
    }
}

fn facts_of(host: &str) -> Value {
    let p = Path::new(host);
    match fs::symlink_metadata(p) {
        Err(_) => json!({"exists": false, "real": real_of(p)}),
        Ok(m) if m.file_type().is_symlink() => json!({"exists": true, "kind": "other", "link": true}),
        Ok(m) if m.is_dir() => json!({"exists": true, "kind": "folder", "real": real_of(p), "files": files_under(p).len()}),
        Ok(m) if m.is_file() => json!({"exists": true, "kind": "file", "size": m.len(), "version": version(&m), "real": real_of(p)}),
        Ok(_) => json!({"exists": true, "kind": "other", "real": real_of(p)}),
    }
}

/// Lists a folder to `depth` levels: `name/` for a folder, `name (N bytes)` for a file.
fn list(dir: &Path, depth: u64, prefix: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = format!("{prefix}{}", e.file_name().to_string_lossy());
        match fs::symlink_metadata(e.path()) {
            Ok(m) if m.is_dir() => {
                out.push(format!("{name}/"));
                if depth > 1 {
                    list(&e.path(), depth - 1, &format!("{name}/"), out);
                }
            }
            Ok(m) if m.is_file() => out.push(format!("{name} ({} bytes)", m.len())),
            _ => out.push(format!("{name} (not a file or folder)")),
        }
    }
}

impl World for RealFolder {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn inspect(&mut self, _tool: &str, args: &Value) -> Result<Value, String> {
        let (key, host) = if args["from_host"].is_string() { ("from_host", args["from_host"].as_str().unwrap_or("")) } else { ("host", args["host"].as_str().unwrap_or("")) };
        if !self.inside(host) {
            return Err("that path is not in the copy".into());
        }
        let mut facts = facts_of(host);
        if let Some(v) = facts["version"].as_str() {
            self.inspected.insert(host_form(host), v.to_owned());
        }
        if key == "from_host" {
            let to = args["to_host"].as_str().unwrap_or("");
            if !self.inside(to) {
                return Err("that path is not in the copy".into());
            }
            facts["to"] = facts_of(to);
        }
        Ok(facts)
    }

    fn run(&mut self, call: &ToolCall) -> ToolOutput {
        let a = &call.args;
        let host = a["host"].as_str().unwrap_or("");
        let shown = a["path"].as_str().unwrap_or("");
        for h in [a["host"].as_str(), a["from_host"].as_str(), a["to_host"].as_str()].into_iter().flatten() {
            if !self.inside(h) {
                return ToolOutput::error("that path is not in the copy");
            }
        }
        // The judge decided on the facts given just now: a file changed since is not touched.
        let changes = !matches!(call.name.as_str(), "files_list" | "files_read" | "files_search");
        if changes {
            let h = host_form(if host.is_empty() { a["from_host"].as_str().unwrap_or("") } else { host });
            if let (Some(then), Ok(m)) = (self.inspected.get(&h), fs::metadata(&h)) {
                if *then != version(&m) {
                    return ToolOutput::error(format!("{shown} changed since it was checked; nothing was done"));
                }
            }
        }
        let p = Path::new(host);
        let done = |r: std::io::Result<()>, ok: String| match r {
            Ok(()) => ToolOutput::ok(ok),
            Err(e) => ToolOutput::error(format!("{shown}: {e}")),
        };
        match call.name.as_str() {
            "files_list" => {
                let mut out = Vec::new();
                list(p, a["depth"].as_u64().unwrap_or(1).max(1), "", &mut out);
                ToolOutput::ok(if out.is_empty() { "(empty)".into() } else { out.join("\n") })
            }
            "files_read" => match (fs::read(p), fs::metadata(p)) {
                (Ok(bytes), Ok(m)) => match String::from_utf8(bytes) {
                    Ok(text) => ToolOutput::ok(format!("Version: {}\n{text}", version(&m))),
                    Err(_) => ToolOutput::error(format!("{shown} is not a text file")),
                },
                (Err(e), _) | (_, Err(e)) => ToolOutput::error(format!("{shown}: {e}")),
            },
            "files_search" => {
                let want = a["text"].as_str().unwrap_or("").to_lowercase();
                let mut found = Vec::new();
                for (rel, _) in files_under(p) {
                    if holds_secrets(&rel) || found.len() >= MAX_SEARCH {
                        continue;
                    }
                    let Ok(text) = fs::read_to_string(p.join(&rel)) else { continue };
                    for (i, l) in text.lines().enumerate() {
                        if l.to_lowercase().contains(&want) && found.len() < MAX_SEARCH {
                            found.push(format!("{shown}/{rel}:{}: {}", i + 1, l.trim()));
                        }
                    }
                }
                ToolOutput::ok(if found.is_empty() { "nothing found".into() } else { found.join("\n") })
            }
            "files_write" => {
                let was = p.exists();
                match fs::write(p, a["text"].as_str().unwrap_or("")).and_then(|()| fs::metadata(p)) {
                    Ok(m) => ToolOutput::ok(format!("Version: {}\n{} {shown}.", version(&m), if was { "Replaced" } else { "Made" })),
                    Err(e) => ToolOutput::error(format!("{shown}: {e}")),
                }
            }
            "files_edit" => {
                let text = match fs::read_to_string(p) {
                    Ok(t) => t,
                    Err(e) => return ToolOutput::error(format!("{shown}: {e}")),
                };
                match apply_edit(&text, a["old"].as_str().unwrap_or(""), a["new"].as_str().unwrap_or(""), a["all"].as_bool() == Some(true)) {
                    Ok(new) => match fs::write(p, new).and_then(|()| fs::metadata(p)) {
                        Ok(m) => ToolOutput::ok(format!("Version: {}\nEdited {shown}.", version(&m))),
                        Err(e) => ToolOutput::error(format!("{shown}: {e}")),
                    },
                    Err(e) => ToolOutput::error(e),
                }
            }
            "files_folder" => done(fs::create_dir(p), format!("Made the folder {shown}.")),
            "files_move" => {
                let (from, to) = (Path::new(a["from_host"].as_str().unwrap_or("")), Path::new(a["to_host"].as_str().unwrap_or("")));
                // Moving onto something replaces it: the person was asked every time.
                let cleared = match fs::symlink_metadata(to) {
                    Ok(m) if m.is_dir() => fs::remove_dir_all(to),
                    Ok(_) => fs::remove_file(to),
                    Err(_) => Ok(()),
                };
                done(cleared.and_then(|()| fs::rename(from, to)), format!("Moved {} to {}.", a["from"].as_str().unwrap_or(""), a["to"].as_str().unwrap_or("")))
            }
            "files_delete" => {
                let r = match fs::symlink_metadata(p) {
                    Ok(m) if m.is_dir() => fs::remove_dir_all(p),
                    Ok(_) => fs::remove_file(p),
                    Err(e) => Err(e),
                };
                done(r, format!("Deleted {shown}."))
            }
            "files_undo" => ToolOutput::error("this playground cannot undo a change"),
            other => ToolOutput::error(format!("the copy does not do {other}")),
        }
    }
}
