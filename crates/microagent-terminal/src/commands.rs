//! What each command does: a table of known programs and cmdlets, read with their arguments.
//! A program this table does not know is "unclear", which asks. Nothing here runs anything.

use microagent::Effect;
use microagent_files::holds_secrets;

use crate::shell::{parse, Redir, Shell, Simple, Word, MAX_DEPTH};

/// Why a command asks every time, beyond its effects.
pub const INSTALL: &str = "it installs software, or runs software fetched from outside the computer";
pub const STOP: &str = "it stops a program; only the person may stop a program the agent did not start";
pub const ADMIN: &str = "it runs as an administrator";
pub const RUNS_CODE: &str = "it runs code that is given as text, which can do anything";
pub const SCHEDULE: &str = "it sets up something that runs by itself later";
pub const SECURITY: &str = "it changes the computer's security settings";
pub const SERVICE: &str = "it changes a service of the computer";
pub const SETTINGS: &str = "it changes a setting that stays after the command ends";
pub const SECRETS: &str = "it touches a file that may hold passwords, keys or other secrets";
pub const DISK: &str = "it erases a disk";
pub const PERMISSIONS: &str = "it changes who may use files";
pub const ENV: &str = "it sets a variable that can change what the command does";
pub const NAME_LATER: &str = "the program's name is only known when it runs";

/// Why a command is refused.
pub const PASSWORD: &str = "a password is never typed by the agent; the person types it";
pub const SHUTDOWN: &str = "it shuts down or restarts the computer; the person does that";
pub const ENCODED: &str = "it runs an encoded command, which the person cannot read; write the command out instead";

/// What one command line does, every command in it counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Its effects, each once. Only `Look` when it only looks.
    pub effects: Vec<Effect>,
    /// What the person is told: what a part does, and that part.
    pub lines: Vec<(String, String)>,
    /// Why it asks every time, beyond its effects.
    pub every_time: Vec<String>,
    /// Why it is refused.
    pub refuse: Vec<String>,
    /// The programs it runs, each once, in the order found.
    pub programs: Vec<String>,
    /// The words that look like paths, as written: arguments and redirections. The terminal
    /// checks each against the folders the person picked.
    pub paths: Vec<String>,
}

impl Found {
    pub fn only_looks(&self) -> bool {
        self.effects.iter().all(|e| *e == Effect::Look)
    }

    fn effect(&mut self, e: Effect) {
        if !self.effects.contains(&e) {
            self.effects.push(e);
        }
    }

    fn line(&mut self, name: &str, value: &str) {
        let l = (name.to_owned(), value.to_owned());
        if !self.lines.contains(&l) {
            self.lines.push(l);
        }
    }

    fn every(&mut self, why: &str) {
        if !self.every_time.iter().any(|w| w == why) {
            self.every_time.push(why.to_owned());
        }
    }

    fn refuse(&mut self, why: &str) {
        if !self.refuse.iter().any(|w| w == why) {
            self.refuse.push(why.to_owned());
        }
    }
}

/// What a command line does.
pub fn assess(line: &str, shell: Shell) -> Found {
    let mut f = Found::default();
    assess_into(line, shell, 0, &mut f);
    if f.effects.is_empty() {
        // Nothing runs: a comment, or nothing at all.
        f.effects.push(Effect::Look);
    }
    let looks = f.effects.len() > 1 && f.effects.contains(&Effect::Look);
    if looks {
        f.effects.retain(|e| *e != Effect::Look);
    }
    f
}

fn assess_into(line: &str, shell: Shell, depth: u32, f: &mut Found) {
    if depth > MAX_DEPTH {
        f.effect(Effect::Unclear);
        f.line("Not understood", "commands hidden inside one another too deeply");
        return;
    }
    let parsed = parse(line, shell);
    for u in &parsed.unclear {
        f.effect(Effect::Unclear);
        f.line("Not understood", u);
    }
    for cmd in &parsed.commands {
        let d = depth + cmd.depth;
        let mut c = Class::default();
        if !cmd.words.is_empty() {
            c = words(&cmd.words, shell, d, f, cmd.call_op);
        }
        redirects(cmd, &mut c);
        let hidden = if d > 0 { " (hidden inside another command)" } else { "" };
        let text = cmd.text();
        if let Some(name) = c.label() {
            f.line(&format!("{name}{hidden}"), &text);
        }
        for (n, v) in &c.lines {
            f.line(n, v);
        }
        for e in &c.effects {
            f.effect(*e);
        }
        for w in &c.every {
            f.every(w);
        }
        for w in &c.refuse {
            f.refuse(w);
        }
        if let Some(p) = &c.program {
            if !f.programs.contains(p) {
                f.programs.push(p.clone());
            }
        }
        let says_only = cmd.words.first().is_some_and(|w| matches!(w.text.to_lowercase().as_str(), "echo" | "printf" | "write-output" | "write-host" | "echo.exe"));
        let args = cmd.words.iter().skip(1).filter(|_| !says_only).map(|w| &w.text);
        let targets = cmd.redirects.iter().filter(|r| r.kind != Redir::Dup && !null_device(&r.target.text)).map(|r| &r.target.text);
        for t in args.chain(targets) {
            if path_like(t, shell) && !f.paths.contains(t) {
                f.paths.push(t.clone());
            }
        }
    }
}

/// Whether a word may name a file outside the folder the command runs in: a full path, a `~`, or
/// one with `..` in it.
pub fn path_like(t: &str, shell: Shell) -> bool {
    let t = t.trim_matches(['\'', '"']);
    let u = t.replace('\\', "/");
    let b = u.as_bytes();
    if u.starts_with('-') || u.contains("://") {
        return false;
    }
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/';
    let root = u.starts_with('/') && (shell == Shell::Posix || u[1..].contains('/'));
    drive || root || u.starts_with('~') || u.split('/').any(|n| n == "..")
}

/// What one command does.
#[derive(Clone, Debug, Default)]
struct Class {
    effects: Vec<Effect>,
    every: Vec<String>,
    refuse: Vec<String>,
    lines: Vec<(String, String)>,
    program: Option<String>,
}

impl Class {
    fn of(effects: &[Effect]) -> Class {
        Class { effects: effects.to_vec(), ..Class::default() }
    }

    fn look() -> Class {
        Class::of(&[Effect::Look])
    }

    fn unclear() -> Class {
        Class::of(&[Effect::Unclear])
    }

    fn every(mut self, why: &str) -> Class {
        if !self.every.iter().any(|w| w == why) {
            self.every.push(why.to_owned());
        }
        self
    }

    fn refuse(mut self, why: &str) -> Class {
        self.refuse.push(why.to_owned());
        self
    }

    fn add(&mut self, e: Effect) {
        if !self.effects.contains(&e) {
            self.effects.push(e);
        }
    }

    fn with(mut self, e: Effect) -> Class {
        self.add(e);
        self
    }

    /// Both together: every effect and reason of each.
    fn and(mut self, other: Class) -> Class {
        for e in other.effects {
            self.add(e);
        }
        for w in other.every {
            self = self.every(&w);
        }
        self.refuse.extend(other.refuse);
        self.lines.extend(other.lines);
        if self.program.is_none() {
            self.program = other.program;
        }
        self
    }

    /// The word for its strongest effect, for the person; `None` when it only looks.
    fn label(&self) -> Option<&'static str> {
        let order = [
            (Effect::Send, "Sends out"),
            (Effect::Buy, "Buys"),
            (Effect::Sign, "Signs"),
            (Effect::Delete, "Deletes"),
            (Effect::Overwrite, "Replaces"),
            (Effect::Unclear, "Not known to only look"),
            (Effect::Change, "Changes"),
            (Effect::Make, "Makes"),
            (Effect::Act, "Reaches out"),
        ];
        order.iter().find(|(e, _)| self.effects.contains(e)).map(|(_, n)| *n)
    }
}

/// Names of files and folders that hold secrets, to try a wildcard against: `.en?` is `.env`.
const SECRET_SAMPLES: &[&str] = &[
    ".env", ".env.local", ".env.production", ".netrc", "_netrc", ".pgpass", ".npmrc", ".pypirc", ".git-credentials", ".htpasswd", ".dockercfg", "credentials", "credentials.json", "secrets.yaml", "secrets.json", "secret.json", "client_secret.json", "service-account.json", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "known_hosts", "authorized_keys", "server.key", "cert.pem", "store.p12", "cert.pfx", "store.jks", "app.keystore", "vault.kdbx", "key.ppk", "file.gpg", "app.token", "vpn.ovpn", "wallet.dat", "logins.json", "key4.db", "login.keychain-db", ".ssh", ".gnupg", ".aws", ".kube", ".azure", ".docker", ".password-store",
];

/// Whether a path with a wildcard could name a file that holds secrets: one of its parts, tried
/// against the names in [`SECRET_SAMPLES`].
fn could_hold_secrets(t: &str) -> bool {
    let u = t.trim_matches(['\'', '"']).replace('\\', "/").to_lowercase();
    u.split('/').any(|part| part.contains(['*', '?', '[']) && SECRET_SAMPLES.iter().any(|s| wildcard(&part.chars().collect::<Vec<_>>(), &s.chars().collect::<Vec<_>>())))
}

/// A shell's wildcard: `*` any run, `?` one character, `[...]` taken as any one character.
fn wildcard(p: &[char], s: &[char]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some('*') => (0..=s.len()).any(|k| wildcard(&p[1..], &s[k..])),
        Some('?') => !s.is_empty() && wildcard(&p[1..], &s[1..]),
        Some('[') => match p.iter().position(|c| *c == ']') {
            Some(end) => !s.is_empty() && wildcard(&p[end + 1..], &s[1..]),
            None => !s.is_empty() && s[0] == '[' && wildcard(&p[1..], &s[1..]),
        },
        Some(c) => s.first() == Some(c) && wildcard(&p[1..], &s[1..]),
    }
}

/// Whether the file a word names is known only when it runs: its last part is a variable, as in
/// `cat $F` or `Get-Content $HOME/$name`.
fn named_later(w: &Word) -> bool {
    let t = w.text.replace('\\', "/");
    let last = t.rsplit('/').next().unwrap_or("");
    let var = last.starts_with('$') && !last.contains(char::is_whitespace);
    (!w.plain && var) || (last.starts_with('%') && last.ends_with('%') && last.len() > 2)
}

/// Whether a target is a device that keeps nothing: `/dev/null`, `NUL`, `$null`.
fn null_device(t: &str) -> bool {
    matches!(t.to_lowercase().as_str(), "/dev/null" | "nul" | "$null" | "/dev/stdout" | "/dev/stderr" | "nul:")
}

fn network_device(t: &str) -> bool {
    let t = t.to_lowercase();
    t.starts_with("/dev/tcp/") || t.starts_with("/dev/udp/")
}

fn redirects(cmd: &Simple, c: &mut Class) {
    for r in &cmd.redirects {
        let t = &r.target.text;
        if network_device(t) {
            c.add(Effect::Send);
            c.lines.push(("Sends to".into(), t.clone()));
            continue;
        }
        match r.kind {
            Redir::Dup => {}
            Redir::Write if null_device(t) => {}
            Redir::Append if null_device(t) => {}
            Redir::Write => {
                c.add(Effect::Overwrite);
                c.lines.push(("Writes to".into(), t.clone()));
            }
            Redir::Append => {
                c.add(Effect::Change);
                c.lines.push(("Adds to".into(), t.clone()));
            }
            Redir::Read => {
                if c.effects.is_empty() {
                    c.add(Effect::Look);
                }
            }
        }
        if r.kind != Redir::Dup && (holds_secrets(t) || could_hold_secrets(t)) {
            *c = std::mem::take(c).every(SECRETS);
            c.lines.push(("Secrets".into(), t.clone()));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Words of a command.

/// Variables a command may be given that change nothing it does.
const SAFE_ENV: &[&str] = &["LANG", "LANGUAGE", "TZ", "NO_COLOR", "TERM", "COLUMNS", "LINES", "CLICOLOR", "FORCE_COLOR", "RUST_BACKTRACE", "RUST_LOG", "CI", "PAGER_NONE"];

fn assignment(w: &Word) -> Option<String> {
    let t = &w.text;
    let eq = t.find('=')?;
    let name = t[..eq].trim_end_matches('+');
    let ok = !name.is_empty() && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| name.to_owned())
}

/// Words that start or end a shell's own structure, with nothing to run in themselves.
const POSIX_LEAD: &[&str] = &["if", "then", "elif", "else", "do", "while", "until", "!", "time", "{", "}", "coproc"];
const POSIX_ONLY: &[&str] = &["fi", "done", "esac", "for", "select", "case", "function", "in", ";;", "]]"];
const PS_KEYWORDS: &[&str] = &[
    "if", "elseif", "else", "foreach", "for", "while", "do", "until", "switch", "try", "catch", "finally", "function", "filter", "param", "return", "exit", "break", "continue", "throw", "trap", "begin", "process", "end", "dynamicparam", "in", "class", "enum", "data",
];

/// What the command made of these words does.
fn words(w: &[Word], shell: Shell, depth: u32, f: &mut Found, call_op: bool) -> Class {
    match shell {
        Shell::Posix => posix_words(w, depth, f),
        Shell::PowerShell => ps_words(w, depth, f, call_op),
    }
}

fn posix_words(w: &[Word], depth: u32, f: &mut Found) -> Class {
    let mut i = 0;
    while i < w.len() && w[i].plain && POSIX_LEAD.contains(&w[i].text.as_str()) {
        i += 1;
    }
    if i < w.len() && w[i].plain && POSIX_ONLY.contains(&w[i].text.as_str()) {
        return Class::look();
    }
    let mut env = Class::default();
    while i < w.len() {
        let Some(name) = assignment(&w[i]) else { break };
        if !SAFE_ENV.contains(&name.as_str()) && !name.starts_with("LC_") {
            env = env.every(ENV).with(Effect::Unclear);
            env.lines.push(("Sets".into(), w[i].text.clone()));
        }
        i += 1;
    }
    if i >= w.len() {
        // Nothing runs, or only variables are set: in the shell, they change what later commands
        // on the line do (`PATH=...; ls`), unless they are harmless ones.
        return if env.effects.is_empty() { Class::look() } else { env };
    }
    env.and(program(&w[i], &w[i + 1..], Shell::Posix, depth, f))
}

const PS_ASSIGN: &[&str] = &["=", "+=", "-=", "*=", "/=", "%=", "??="];

fn ps_words(w: &[Word], depth: u32, f: &mut Found, call_op: bool) -> Class {
    let first = &w[0];
    if call_op {
        return program(first, &w[1..], Shell::PowerShell, depth, f);
    }
    let lower = first.text.to_lowercase();
    if first.plain && PS_KEYWORDS.contains(&lower.as_str()) {
        return Class::look();
    }
    if first.plain && lower == "using" {
        return Class::unclear();
    }
    // Setting an environment variable, a function, an alias or a default for every cmdlet's
    // parameters changes what later commands do.
    if first.text.starts_with('$') && ps_changes_later(&lower) && (w.len() >= 2 && w[1].plain && PS_ASSIGN.contains(&w[1].text.as_str()) || lower.contains('=') || lower.contains('.') || lower.contains('[') || lower.starts_with("$psdefaultparametervalues")) {
        let mut c = Class::unclear().every(ENV);
        c.lines.push(("Sets".into(), w.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" ")));
        if w.len() > 2 && w[1].plain && PS_ASSIGN.contains(&w[1].text.as_str()) {
            c = c.and(ps_words(&w[2..], depth, f, false));
        }
        return c;
    }
    // An assignment: what is on its right may be a command.
    if w.len() >= 2 && w[1].plain && PS_ASSIGN.contains(&w[1].text.as_str()) {
        return if w.len() > 2 { ps_words(&w[2..], depth, f, false) } else { Class::look() };
    }
    if first.text.starts_with('$') {
        if let Some(eq) = first.text.find('=') {
            let rhs = &first.text[eq + 1..];
            if !rhs.is_empty() && !rhs.starts_with('=') {
                let mut rest = vec![Word { text: rhs.to_owned(), plain: !rhs.contains('$'), ..Word::default() }];
                rest.extend_from_slice(&w[1..]);
                return ps_words(&rest, depth, f, false);
            }
        }
    }
    // An expression, not a command: a value, a variable, a string, a type.
    let t = first.text.as_str();
    let expression = first.quoted || t.starts_with(['$', '[', '(', '@', '!', '{']) || t.chars().next().is_some_and(|c| c.is_ascii_digit()) || (t.starts_with('-') && t.chars().nth(1).is_some_and(|c| c.is_ascii_digit()));
    if expression {
        if w.iter().any(|x| x.text.contains("::")) {
            let mut c = Class::unclear().every("it calls .NET directly, which can do anything");
            c.lines.push(("Calls .NET".into(), w.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" ")));
            return c;
        }
        if w.iter().any(|x| x.call) {
            let mut c = Class::unclear();
            c.lines.push(("Calls a method".into(), w.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" ")));
            return c;
        }
        return Class::look();
    }
    program(first, &w[1..], Shell::PowerShell, depth, f)
}

/// A PowerShell variable whose change reaches later commands: `$env:X`, `${function:ls}`,
/// `$alias:dir`, `$PSDefaultParameterValues` and the like, in any scope.
fn ps_changes_later(lower_first: &str) -> bool {
    let v = lower_first.trim_start_matches('$').trim_start_matches('{');
    let v = ["global:", "script:", "local:", "private:"].iter().fold(v, |v, s| v.strip_prefix(s).unwrap_or(v));
    ["env:", "function:", "alias:", "variable:", "psdefaultparametervalues", "psmoduleautoloadingpreference", "executioncontext", "pshome", "profile"].iter().any(|p| v.starts_with(p))
}

/// Directories whose programs are the system's own, so `/usr/bin/ls` is `ls`.
const SYSTEM_DIRS: &[&str] = &["/bin", "/usr/bin", "/usr/local/bin", "/sbin", "/usr/sbin", "c:/windows/system32", "c:/windows", "/c/windows/system32", "c:/windows/system32/windowspowershell/v1.0"];

/// A program's name as the table knows it, or why it cannot be known.
fn program_name(w: &Word) -> Result<String, String> {
    if !w.plain {
        return Err(NAME_LATER.to_owned());
    }
    let t = w.text.replace('\\', "/");
    let (dir, base) = match t.rfind('/') {
        Some(i) => (Some(t[..i].to_lowercase()), &t[i + 1..]),
        None => (None, t.as_str()),
    };
    if let Some(d) = dir {
        if !SYSTEM_DIRS.contains(&d.as_str()) {
            return Err(format!("it runs a program by its path: {}", w.text));
        }
    }
    let mut name = base.to_lowercase();
    for ext in [".exe", ".com", ".cmd", ".bat"] {
        if let Some(s) = name.strip_suffix(ext) {
            name = s.to_owned();
        }
    }
    if [".ps1", ".sh", ".py", ".js", ".vbs", ".psm1", ".rb", ".pl"].iter().any(|e| name.ends_with(e)) {
        return Err(format!("it runs the script {}", w.text));
    }
    Ok(name)
}

/// The arguments' text, lower case.
fn low(args: &[Word]) -> Vec<String> {
    args.iter().map(|a| a.text.to_lowercase()).collect()
}

fn has(args: &[Word], any: &[&str]) -> bool {
    low(args).iter().any(|a| any.contains(&a.as_str()))
}

fn has_start(args: &[Word], any: &[&str]) -> bool {
    low(args).iter().any(|a| any.iter().any(|s| a.starts_with(s)))
}

/// `set -o pipefail` and the like: shell options by name, nothing else.
fn set_option_only(args: &[Word]) -> bool {
    !args.is_empty()
        && args.iter().enumerate().all(|(i, a)| {
            let t = a.text.as_str();
            matches!(t, "-o" | "+o") || (i > 0 && (args[i - 1].text.starts_with('-') || args[i - 1].text.starts_with('+')) && args[i - 1].text.ends_with('o') && t.chars().all(|c| c.is_ascii_lowercase())) || ((t.starts_with('-') || t.starts_with('+')) && t.len() > 1 && t[1..].chars().all(|c| c.is_ascii_alphabetic()))
        })
}

/// A long option as written or shortened, as getopt takes it: `--dele` for `--delete`, with or
/// without `=value`. Case counts. `min` is the fewest characters, dashes included, that count.
fn long(args: &[Word], full: &str, min: usize) -> bool {
    args.iter().any(|a| {
        let name = a.text.split('=').next().unwrap_or("");
        name.starts_with("--") && name.len() >= min && full.starts_with(name)
    })
}

/// One of these words exactly, case counting: git's `-D` is not its `-d`.
fn has_cs(args: &[Word], any: &[&str]) -> bool {
    args.iter().any(|a| any.contains(&a.text.as_str()))
}

/// A short flag in a cluster, like the `f` in `-rf`.
fn short(args: &[Word], flag: char) -> bool {
    args.iter().any(|a| a.text.starts_with('-') && !a.text.starts_with("--") && a.text.len() > 1 && a.text[1..].chars().all(|c| c.is_ascii_alphanumeric()) && a.text[1..].contains(flag))
}

fn positional(args: &[Word]) -> Vec<&Word> {
    args.iter().filter(|a| !a.text.starts_with('-') || a.text == "-").collect()
}

/// A PowerShell parameter by name, as written or shortened to at least `min` letters, with or
/// without `:value`.
fn ps_param(args: &[Word], name: &str, min: usize) -> Option<usize> {
    args.iter().position(|a| {
        let t = a.text.to_lowercase();
        let Some(p) = t.strip_prefix('-') else { return false };
        let p = p.split(':').next().unwrap_or("");
        p.len() >= min && name.starts_with(p)
    })
}

/// What one program does with these arguments.
fn program(first: &Word, args: &[Word], shell: Shell, depth: u32, f: &mut Found) -> Class {
    let name = match program_name(first) {
        Ok(n) => n,
        Err(why) => {
            let mut c = Class::unclear();
            c.program = Some(first.text.clone());
            c.lines.push(("Not known to only look".into(), why.clone()));
            if why == NAME_LATER {
                c = c.every(NAME_LATER);
            }
            return c;
        }
    };
    let c = if shell == Shell::PowerShell {
        match ps_cmdlet(&name, args, depth, f) {
            Some(c) => c,
            None => common(&name, args, shell, depth, f),
        }
    } else {
        common(&name, args, shell, depth, f)
    };
    let mut c = c;
    if c.program.is_none() {
        c.program = Some(name.clone());
    }
    let effects = c.effects.clone();
    c.and(arguments(&name, args, &effects))
}

/// What the arguments of any command add: secrets, passwords, other computers.
fn arguments(name: &str, args: &[Word], effects: &[Effect]) -> Class {
    let mut c = Class::default();
    let says_only = matches!(name, "echo" | "printf" | "write-output" | "write-host" | "test" | "[" | "[[");
    // Programs that only list names or count, never show what is in the files.
    let lists_only = matches!(name, "ls" | "dir" | "vdir" | "tree" | "du" | "wc" | "stat" | "basename" | "dirname" | "cd" | "pushd" | "set-location" | "push-location" | "test-path" | "get-childitem" | "gci");
    for a in args {
        let t = &a.text;
        let l = t.to_lowercase();
        if l.starts_with("--password") || l.starts_with("-password") || l.starts_with("--passwd") || l.starts_with("/password") {
            c = c.refuse(PASSWORD);
        }
        if says_only {
            continue;
        }
        if holds_secrets(t.trim_matches(['\'', '"'])) || (!lists_only && could_hold_secrets(t)) {
            c = c.every(SECRETS);
            c.lines.push(("Secrets".into(), t.clone()));
        } else if !lists_only && !t.starts_with('-') && named_later(a) {
            c.add(Effect::Unclear);
            c.lines.push(("Not known which file".into(), t.clone()));
        }
        // Where a variable, a registry or another drive leads, or the value of `-Path:...`:
        // nobody can check it against the picked folders.
        let value = if t.starts_with('-') { t.split_once(':').map(|(_, v)| v.trim_matches(['\'', '"'])) } else { Some(t.trim_matches(['\'', '"'])) };
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            let lv = v.to_lowercase();
            let registry = ["hkcu:", "hklm:", "hkcr:", "hku:", "hkcc:", "registry::", "cert:", "wsman:"].iter().any(|d| lv.starts_with(d));
            let variable = !a.plain && (v.starts_with('$') || v.starts_with("${")) || (v.starts_with('%') && v[1..].contains('%'));
            if registry && !effects.iter().all(|e| *e == Effect::Look) {
                c = c.every(SETTINGS).with(Effect::Unclear);
                c.lines.push(("Changes the registry or a store".into(), t.clone()));
            } else if variable && !effects.iter().all(|e| *e == Effect::Look) {
                c.add(Effect::Unclear);
                c.lines.push(("Not known where it leads".into(), t.clone()));
            } else if t.starts_with('-') && v != t && path_like(v, Shell::PowerShell) {
                c.add(Effect::Unclear);
                c.lines.push(("Not known where it leads".into(), t.clone()));
            }
        }
        let unc = (t.starts_with("\\\\") || t.starts_with("//")) && t[2..].chars().next().is_some_and(|ch| ch.is_alphanumeric());
        if unc {
            c.add(Effect::Send);
            c.lines.push(("Reaches another computer".into(), t.clone()));
        }
        let only_looks = effects.iter().all(|e| *e == Effect::Look);
        // PowerShell's drives of variables, functions and aliases: `New-Item alias:ls`.
        let mut drive = l.trim_start_matches(['\'', '"']);
        if drive.starts_with('-') {
            drive = drive.split_once(':').map_or("", |(_, v)| v.trim_start_matches(['\'', '"']));
        }
        if !only_looks && ["env:", "function:", "alias:", "variable:"].iter().any(|d| drive.starts_with(d)) {
            c = c.every(ENV).with(Effect::Unclear);
            c.lines.push(("Sets".into(), t.clone()));
        }
        if !only_looks && (l.contains("://") && !l.starts_with("file://")) {
            c.add(Effect::Send);
            c.lines.push(("Sends to".into(), t.clone()));
        }
    }
    c
}

fn nested(code: &str, shell: Shell, depth: u32, f: &mut Found) -> Class {
    let mut inner = Found::default();
    assess_into(code, shell, depth + 1, &mut inner);
    let mut c = Class::default();
    for e in &inner.effects {
        c.add(*e);
    }
    if c.effects.is_empty() {
        c.add(Effect::Look);
    }
    c.every = inner.every_time.clone();
    c.refuse = inner.refuse.clone();
    for (n, v) in inner.lines {
        f.line(&n, &v);
    }
    for p in inner.programs {
        if !f.programs.contains(&p) {
            f.programs.push(p);
        }
    }
    c
}

/// Skips a wrapper's own options: those in `with_value` take the next word too.
fn after_options<'a>(args: &'a [Word], with_value: &[&str]) -> &'a [Word] {
    let mut i = 0;
    while i < args.len() && args[i].text.starts_with('-') && args[i].text != "-" {
        if args[i].text == "--" {
            i += 1;
            break;
        }
        if with_value.contains(&args[i].text.as_str()) {
            i += 1;
        }
        i += 1;
    }
    &args[i.min(args.len())..]
}

/// The command a wrapper runs, judged as it is.
fn wrapped(rest: &[Word], shell: Shell, depth: u32, f: &mut Found) -> Class {
    if rest.is_empty() {
        return Class::look();
    }
    let mut c = match shell {
        Shell::Posix => posix_words(rest, depth, f),
        Shell::PowerShell => program(&rest[0], &rest[1..], shell, depth, f),
    };
    let p = c.program.take();
    if let Some(p) = p {
        if !f.programs.contains(&p) {
            f.programs.push(p);
        }
    }
    c
}

fn only_version(args: &[Word]) -> bool {
    args.len() == 1 && matches!(args[0].text.as_str(), "--version" | "--help" | "-V" | "/?" | "version")
}

/// The table of programs, the same in every shell.
fn common(name: &str, args: &[Word], shell: Shell, depth: u32, f: &mut Found) -> Class {
    use Effect::*;
    if only_version(args) && !matches!(name, "sudo" | "eval") {
        return Class::look();
    }
    let pos = positional(args);
    match name {
        // Only look.
        "ls" | "dir" | "vdir" | "cat" | "tac" | "head" | "tail" | "wc" | "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" | "pwd" | "echo" | "printf" | "which" | "whereis" | "type" | "whoami" | "id" | "groups" | "uname" | "file" | "stat" | "du" | "df" | "tree" | "cut" | "tr" | "diff" | "cmp" | "comm" | "basename" | "dirname" | "realpath" | "readlink" | "printenv" | "true" | "false" | "test" | "[" | "[[" | "seq" | "nl" | "od" | "hexdump" | "md5sum" | "sha1sum" | "sha224sum" | "sha256sum" | "sha384sum" | "sha512sum" | "b2sum" | "cksum" | "sum" | "column" | "jq" | "fold" | "fmt" | "paste" | "expand" | "unexpand" | "rev" | "strings" | "less" | "more" | "ps" | "free" | "uptime" | "w" | "who" | "locale" | "tty" | "nproc" | "arch" | "getconf" | "man" | "help" | "info" | "apropos" | "whatis" | "history" | "cd" | "pushd" | "popd" | "dirs" | "exit" | "return" | "break" | "continue" | "shift" | "read" | "wait" | "sleep" | "jobs" | "ulimit" | "cal" | "expr" | "lsblk" | "lscpu" | "lsusb" | "lspci" | "top" | "htop" | "vmstat" | "iostat" | "where" | "findstr" | "systeminfo" | "tasklist" | "ver" | "getmac" | "col" | "look" | "factor" | "numfmt" | "tsort" | "join" | "base64" | "base32" | "envsubst" | "yes" | "zcat" | "bzcat" | "xzcat" | "zless" | "zgrep" | ":" => Class::look(),
        // Listing aliases, variables or options only looks; setting one changes what every later
        // command does: `export GIT_EXTERNAL_DIFF=...`, `alias ls='rm -rf'`.
        "export" | "unset" | "alias" | "unalias" | "declare" | "typeset" | "local" | "readonly" | "shopt" | "hash" | "umask" | "enable" | "trap" if args.is_empty() || (args.iter().all(|a| a.text.starts_with('-')) && has(args, &["-p"])) => Class::look(),
        "set" if args.iter().all(|a| (a.text.starts_with('-') || a.text.starts_with('+')) && a.text[1..].chars().all(|c| c.is_ascii_alphabetic()) && a.text != "--") || set_option_only(args) => Class::look(),
        "export" | "unset" | "alias" | "unalias" | "declare" | "typeset" | "local" | "readonly" | "shopt" | "hash" | "umask" | "enable" | "trap" | "set" => {
            let mut c = Class::unclear().every(ENV);
            c.lines.push(("Sets".into(), format!("{name} {}", args.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" "))));
            c
        }
        "date" if has_start(args, &["-s", "--set"]) => Class::of(&[Change]).every(SETTINGS),
        "date" => Class::look(),
        "hostname" if !pos.is_empty() => Class::of(&[Change]).every(SETTINGS),
        "hostname" => Class::look(),
        "sort" if long(args, "--compress-program", 5) => Class::unclear().every(RUNS_CODE),
        "sort" | "shuf" | "iconv" if short(args, 'o') || has_start(args, &["-o"]) || long(args, "--output", 3) => Class::of(&[Overwrite]),
        "sort" | "shuf" | "iconv" => Class::look(),
        "uniq" if pos.len() >= 2 => Class::of(&[Overwrite]),
        "uniq" => Class::look(),
        "xxd" if short(args, 'r') => Class::unclear(),
        "xxd" if pos.len() >= 2 => Class::of(&[Overwrite]),
        "xxd" => Class::look(),
        "find" => find(args, shell, depth, f),
        "sed" => sed(args),
        "awk" | "gawk" | "mawk" | "nawk" => awk(args),

        // Wrappers: the command they run is what counts.
        "env" => {
            let rest = after_options(args, &["-u", "-C", "-S"]);
            if has(args, &["-S", "--split-string"]) {
                return Class::unclear().every(RUNS_CODE);
            }
            if rest.is_empty() {
                Class::look()
            } else {
                wrapped(rest, Shell::Posix, depth, f)
            }
        }
        "nice" | "nohup" | "time" | "command" | "builtin" | "stdbuf" | "exec" | "ionice" | "caffeinate" | "unbuffer" => {
            if name == "command" && has(args, &["-v", "-V"]) {
                return Class::look();
            }
            wrapped(after_options(args, &["-n", "-c", "-i", "-o", "-e"]), shell, depth, f)
        }
        "timeout" => {
            let rest = after_options(args, &["-s", "-k", "--signal", "--kill-after"]);
            wrapped(rest.get(1..).unwrap_or(&[]), shell, depth, f)
        }
        "xargs" => {
            let rest = after_options(args, &["-I", "-i", "-n", "-L", "-l", "-P", "-d", "-E", "-e", "-s", "-a", "--max-args", "--max-procs", "--delimiter", "--arg-file"]);
            if rest.is_empty() {
                Class::look()
            } else {
                wrapped(rest, shell, depth, f)
            }
        }
        "watch" => {
            let rest = after_options(args, &["-n", "-d", "--interval"]);
            if rest.iter().all(|w| w.plain) && !rest.is_empty() {
                let code = rest.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                nested(&code, Shell::Posix, depth, f)
            } else {
                Class::unclear()
            }
        }
        "sudo" | "doas" | "gsudo" | "pkexec" => wrapped(after_options(args, &["-u", "-g", "-C", "-h", "-p", "-U", "-r", "-t"]), shell, depth, f).every(ADMIN),
        "su" => match args.iter().position(|a| a.text == "-c" || a.text == "--command") {
            Some(i) if args.get(i + 1).is_some_and(|a| a.plain) => nested(&args[i + 1].text, Shell::Posix, depth, f).every(ADMIN),
            _ => Class::unclear().every(ADMIN),
        },
        "runas" => Class::unclear().every(ADMIN),

        // Shells and interpreters.
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash" | "fish" | "mksh" | "busybox" => posix_shell(args, depth, f),
        "pwsh" | "powershell" => powershell(args, depth, f),
        "cmd" => Class::unclear().every(RUNS_CODE),
        "eval" => {
            if args.iter().all(|a| a.plain) {
                let code = args.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ");
                nested(&code, shell, depth, f)
            } else {
                Class::unclear().every(RUNS_CODE)
            }
        }
        "source" | "." => Class::unclear().every(RUNS_CODE),
        "python" | "python3" | "python2" | "py" | "node" | "nodejs" | "ruby" | "perl" | "php" | "deno" | "bun" | "lua" | "rscript" | "osascript" | "wscript" | "cscript" | "irb" | "ipython" | "tclsh" | "jshell" | "groovy" => interpreter(name, args),

        // Version control and builds.
        "git" => git(args),
        "cargo" => cargo(args),
        "npm" | "pnpm" | "yarn" => npm(args),
        "npx" | "pnpx" | "bunx" | "uvx" | "pipx" => Class::of(&[Change]).every(INSTALL),
        "pip" | "pip3" | "uv" | "poetry" | "conda" | "mamba" | "gem" | "composer" | "brew" | "apt" | "apt-get" | "yum" | "dnf" | "pacman" | "zypper" | "apk" | "choco" | "winget" | "scoop" | "snap" | "flatpak" | "port" | "nix-env" | "rustup" | "nvm" | "sdk" => packages(name, args),
        "go" => go(args),
        "dotnet" => dotnet(args),
        "make" | "cmake" | "ninja" | "gradle" | "gradlew" | "mvn" | "mvnw" | "ant" | "msbuild" | "meson" | "bazel" | "javac" | "gcc" | "g++" | "cc" | "c++" | "clang" | "clang++" | "rustc" | "tsc" | "pytest" | "jest" | "vitest" | "mocha" | "eslint" | "prettier" | "black" | "ruff" | "rustfmt" | "swift" | "swiftc" | "kotlinc" | "zig" | "ghc" | "latexmk" | "pdflatex" | "xelatex" | "pandoc" | "wasm-pack" | "trunk" | "vite" | "webpack" | "esbuild" | "mypy" | "flake8" | "pylint" | "tox" | "nox" => Class::of(&[Change]),

        // Files.
        "mkdir" => Class::of(&[Make]),
        "touch" => Class::of(&[Change]),
        "chmod" | "chgrp" | "attrib" => Class::of(&[Change]),
        "chown" | "icacls" | "cacls" | "takeown" | "setfacl" | "chattr" => Class::of(&[Change]).every(PERMISSIONS),
        "ln" | "mklink" if short(args, 'f') || has(args, &["--force"]) => Class::of(&[Overwrite]),
        "ln" | "mklink" => Class::of(&[Make]),
        "cp" | "copy" | "xcopy" if short(args, 'n') || has_start(args, &["--no-clobber", "--update=none"]) => Class::of(&[Make]),
        "cp" | "copy" | "xcopy" => Class::of(&[Overwrite]),
        "robocopy" if has(args, &["/mir", "/purge"]) => Class::of(&[Overwrite, Delete]),
        "robocopy" => Class::of(&[Overwrite]),
        "mv" | "move" | "ren" | "rename" if short(args, 'n') || has(args, &["--no-clobber"]) => Class::of(&[Change]),
        "mv" | "move" | "ren" | "rename" => Class::of(&[Change, Overwrite]),
        "install" => Class::of(&[Overwrite]),
        "patch" => Class::of(&[Change]),
        "tee" if pos.is_empty() => Class::look(),
        "tee" if short(args, 'a') || has(args, &["--append"]) => Class::of(&[Change]),
        "tee" => Class::of(&[Overwrite]),
        "tar" | "bsdtar" => tar(args),
        "zip" => Class::of(&[Overwrite]),
        "unzip" if short(args, 'l') || short(args, 'v') || short(args, 't') || short(args, 'Z') => Class::look(),
        "unzip" => Class::of(&[Overwrite]),
        "7z" | "7za" | "7zr" => match pos.first().map(|w| w.text.to_lowercase()).as_deref() {
            Some("l" | "t" | "h" | "i") => Class::look(),
            Some("d") => Class::of(&[Delete]),
            Some("x" | "e" | "a" | "u" | "rn") => Class::of(&[Overwrite]),
            _ => Class::unclear(),
        },
        "gzip" | "gunzip" | "bzip2" | "bunzip2" | "xz" | "unxz" | "zstd" | "unzstd" | "compress" | "uncompress" | "lz4" => {
            if short(args, 'c') || short(args, 'l') || short(args, 't') || has(args, &["--stdout", "--list", "--test"]) {
                Class::look()
            } else if short(args, 'k') || has(args, &["--keep"]) {
                Class::of(&[Make])
            } else {
                Class::of(&[Overwrite])
            }
        }
        "truncate" => Class::of(&[Overwrite]),
        "dd" if has_start(args, &["of="]) => Class::of(&[Overwrite]),
        "dd" => Class::unclear(),
        "split" | "csplit" => Class::of(&[Make]),
        "rm" | "rmdir" | "unlink" | "del" | "erase" | "rd" | "shred" | "wipe" | "srm" | "trash" | "trash-put" => Class::of(&[Delete]),
        n if n.starts_with("mkfs") => Class::of(&[Delete]).every(DISK),
        "fdisk" | "parted" | "format" | "diskpart" | "wipefs" | "sgdisk" | "cipher" => Class::of(&[Delete]).every(DISK),

        // Programs and the computer.
        "kill" | "pkill" | "killall" | "taskkill" | "xkill" | "skill" => Class::of(&[Change]).every(STOP),
        "shutdown" | "reboot" | "halt" | "poweroff" | "logoff" => Class::unclear().refuse(SHUTDOWN),
        "systemctl" | "service" | "launchctl" | "sc" => match pos.first().map(|w| w.text.to_lowercase()).as_deref() {
            Some("status" | "list-units" | "list-unit-files" | "is-active" | "is-enabled" | "show" | "cat" | "list" | "query" | "queryex" | "qc" | "print") => Class::look(),
            _ => Class::of(&[Change]).every(SERVICE),
        },
        "crontab" if has(args, &["-l"]) => Class::look(),
        "crontab" | "at" | "batch" => Class::of(&[Change]).every(SCHEDULE),
        "schtasks" if has(args, &["/query"]) => Class::look(),
        "schtasks" => Class::of(&[Change]).every(SCHEDULE),
        "reg" if pos.first().is_some_and(|w| w.text.eq_ignore_ascii_case("query")) => Class::look(),
        "reg" | "regedit" | "setx" | "bcdedit" | "defaults" | "gsettings" => Class::of(&[Change]).every(SETTINGS),
        "netsh" | "ufw" | "iptables" | "nft" | "firewall-cmd" | "csrutil" | "spctl" | "setenforce" => Class::of(&[Change]).every(SECURITY),
        "passwd" | "chpasswd" | "sshpass" => Class::unclear().refuse(PASSWORD),
        "useradd" | "userdel" | "usermod" | "adduser" | "deluser" | "groupadd" | "net" | "dscl" => Class::of(&[Change]).every(SETTINGS),
        "gpg" | "gpg2" if has(args, &["--sign", "-s", "--clearsign", "--clear-sign", "--detach-sign", "-b"]) || short(args, 's') => Class::of(&[Sign]),
        "gpg" | "gpg2" if has(args, &["--list-keys", "-k", "--list-secret-keys", "-K", "--verify", "--fingerprint"]) => Class::look(),
        "gpg" | "gpg2" => Class::unclear(),
        "signtool" | "codesign" | "jarsigner" | "osslsigncode" => Class::of(&[Sign]),
        "ssh-keygen" | "ssh-add" | "certutil" | "openssl" => Class::unclear(),

        // Other computers.
        "curl" | "wget" | "http" | "https" | "xh" | "httpie" | "aria2c" | "ssh" | "scp" | "sftp" | "ftp" | "tftp" | "nc" | "ncat" | "netcat" | "socat" | "telnet" | "mail" | "mailx" | "sendmail" | "mutt" | "msmtp" | "ping" | "ping6" | "traceroute" | "tracert" | "tracepath" | "mtr" | "nslookup" | "dig" | "host" | "whois" | "nmap" | "smbclient" | "bitsadmin" | "ngrok" | "cloudflared" => {
            let mut c = Class::of(&[Send]);
            c.lines.push(("Sends out".into(), format!("{name} reaches another computer")));
            c
        }
        "rsync" => {
            let remote = pos.iter().any(|w| w.text.contains("::") || w.text.contains("://") || (w.text.contains(':') && !w.text.get(1..2).is_some_and(|s| s == ":")));
            let mut c = if remote { Class::of(&[Send]) } else { Class::of(&[Overwrite]) };
            if has_start(args, &["--delete", "--remove-source-files"]) {
                c.add(Delete);
            }
            c
        }
        "gh" => match (pos.first().map(|w| w.text.to_lowercase()), pos.get(1).map(|w| w.text.to_lowercase())) {
            (Some(a), Some(b)) if a == "auth" && b == "status" => Class::look(),
            (Some(_), Some(b)) if matches!(b.as_str(), "list" | "view" | "status" | "diff" | "checks" | "watch") => Class::of(&[Act]),
            _ => Class::of(&[Send]),
        },
        "docker" | "podman" | "kubectl" | "helm" | "az" | "aws" | "gcloud" | "terraform" | "tofu" | "pulumi" | "heroku" | "vercel" | "netlify" | "fly" | "flyctl" | "firebase" | "wrangler" | "supabase" => match pos.first().map(|w| w.text.to_lowercase()).as_deref() {
            Some("get" | "describe" | "logs" | "ps" | "images" | "inspect" | "version" | "plan" | "list" | "ls" | "show" | "status" | "top" | "explain" | "whoami") => Class::of(&[Act]),
            _ => Class::of(&[Send]),
        },
        _ => {
            let mut c = Class::unclear();
            c.lines.push(("Not known to only look".into(), format!("{name} is not a program known to only look")));
            c
        }
    }
}

fn find(args: &[Word], shell: Shell, depth: u32, f: &mut Found) -> Class {
    let mut c = Class::look();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].text.as_str();
        match a {
            "-delete" => c.add(Effect::Delete),
            "-fprint" | "-fprint0" | "-fprintf" | "-fls" => c.add(Effect::Overwrite),
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let start = i + 1;
                let mut j = start;
                while j < args.len() && !matches!(args[j].text.as_str(), ";" | "+") {
                    j += 1;
                }
                let inner: Vec<Word> = args[start..j].iter().filter(|w| w.text != "{}").cloned().collect();
                if inner.is_empty() {
                    c = c.and(Class::unclear());
                } else {
                    let mut ran = match shell {
                        Shell::Posix => posix_words(&inner, depth + 1, f),
                        Shell::PowerShell => program(&inner[0], &inner[1..], Shell::Posix, depth + 1, f),
                    };
                    let text = inner.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                    if let Some(l) = ran.label() {
                        ran.lines.push((format!("{l} (hidden inside another command)"), text));
                    }
                    if let Some(p) = ran.program.take() {
                        if !f.programs.contains(&p) {
                            f.programs.push(p);
                        }
                    }
                    c = c.and(ran);
                }
                i = j;
            }
            _ => {}
        }
        i += 1;
    }
    if c.effects.len() > 1 {
        c.effects.retain(|e| *e != Effect::Look);
    }
    c
}

/// sed's long options that neither run nor write anything, written out in full.
const SED_PLAIN_LONG: &[&str] = &["--quiet", "--silent", "--regexp-extended", "--posix", "--separate", "--null-data", "--zero-terminated", "--unbuffered", "--line-length", "--debug", "--sandbox", "--follow-symlinks", "--binary"];

fn sed(args: &[Word]) -> Class {
    let mut in_place = false;
    let mut scripts: Vec<&Word> = Vec::new();
    let mut explicit = false;
    let mut i = 0;
    while i < args.len() {
        let t = args[i].text.as_str();
        if t == "--" {
            break;
        }
        if let Some(long) = t.strip_prefix("--") {
            let name = format!("--{}", long.split('=').next().unwrap_or(""));
            if name == "--expression" && !t.contains('=') {
                explicit = true;
                if let Some(s) = args.get(i + 1) {
                    scripts.push(s);
                }
                i += 2;
                continue;
            }
            if name.len() >= 4 && "--in-place".starts_with(&name) {
                in_place = true;
            } else if !SED_PLAIN_LONG.contains(&name.as_str()) {
                // A script, a file of scripts, or a shortened option: getopt takes `--in` for
                // `--in-place` and `--e=` for `--expression=`.
                return Class::unclear().every(RUNS_CODE);
            }
            i += 1;
            continue;
        }
        if t.starts_with('-') && t.len() > 1 {
            let flags: Vec<char> = t[1..].chars().collect();
            for (k, ch) in flags.iter().enumerate() {
                let last = k + 1 == flags.len();
                match ch {
                    'n' | 's' | 'E' | 'r' | 'u' | 'z' | 'b' => {}
                    // A suffix for the copy may follow: the rest is not flags.
                    'i' => {
                        in_place = true;
                        break;
                    }
                    'l' => break,
                    'e' if last => {
                        explicit = true;
                        if let Some(s) = args.get(i + 1) {
                            scripts.push(s);
                        }
                        i += 1;
                    }
                    // A script or a file name joined to its flag, a file of scripts, or a flag
                    // nobody knows.
                    _ => return Class::unclear().every(RUNS_CODE),
                }
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    if !explicit {
        if let Some(s) = positional(args).first() {
            scripts.push(s);
        }
    }
    let safe = !scripts.is_empty() && scripts.iter().all(|s| s.plain && safe_sed(&s.text));
    let mut c = if safe { Class::look() } else { Class::unclear() };
    if in_place {
        c = Class::of(&[Effect::Change]).and(if safe { Class::default() } else { Class::unclear() });
    }
    c
}

/// Whether a sed script only prints: no `w` (write a file), no `e` (run a command).
pub fn safe_sed(script: &str) -> bool {
    let c: Vec<char> = script.chars().collect();
    let n = c.len();
    let mut i = 0;
    let skip_delim = |i: &mut usize, d: char| -> bool {
        // From just after an opening delimiter to just after its closing one.
        while *i < n {
            if c[*i] == '\\' {
                *i += 2;
                continue;
            }
            if c[*i] == d {
                *i += 1;
                return true;
            }
            *i += 1;
        }
        false
    };
    loop {
        while i < n && (c[i].is_whitespace() || c[i] == ';') {
            i += 1;
        }
        if i >= n {
            return true;
        }
        // Addresses.
        loop {
            match c.get(i) {
                Some(d) if d.is_ascii_digit() || matches!(d, '$' | ',' | '~' | '+' | '!' | ' ') => i += 1,
                Some('/') => {
                    i += 1;
                    if !skip_delim(&mut i, '/') {
                        return false;
                    }
                    while i < n && matches!(c[i], 'I' | 'M') {
                        i += 1;
                    }
                }
                _ => break,
            }
        }
        let Some(&cmd) = c.get(i) else { return true };
        i += 1;
        match cmd {
            'p' | 'd' | 'D' | 'P' | 'n' | 'N' | 'h' | 'H' | 'g' | 'G' | 'x' | 'l' | 'z' | '=' | '{' | '}' => {}
            'q' | 'Q' => {
                while i < n && c[i].is_ascii_digit() {
                    i += 1;
                }
            }
            's' | 'y' => {
                let Some(&d) = c.get(i) else { return false };
                if d == '\\' || d == '\n' {
                    return false;
                }
                i += 1;
                if !skip_delim(&mut i, d) || !skip_delim(&mut i, d) {
                    return false;
                }
                if cmd == 's' {
                    while i < n && matches!(c[i], 'g' | 'p' | 'i' | 'I' | 'm' | 'M' | '0'..='9') {
                        i += 1;
                    }
                }
            }
            'a' | 'i' | 'c' | ':' | 'b' | 't' | 'T' => {
                while i < n && c[i] != '\n' && !(matches!(cmd, ':' | 'b' | 't' | 'T') && c[i] == ';') {
                    i += 1;
                }
            }
            _ => return false,
        }
    }
}

/// awk's long options that neither run more code nor write anything, written out in full.
const AWK_PLAIN_LONG: &[&str] = &["--field-separator", "--assign", "--posix", "--traditional", "--re-interval", "--characters-as-bytes", "--sandbox", "--use-lc-numeric", "--non-decimal-data", "--csv", "--copyright", "--lint"];

fn awk(args: &[Word]) -> Class {
    let mut i = 0;
    while i < args.len() && args[i].text.starts_with('-') && args[i].text != "-" {
        let t = args[i].text.as_str();
        if t == "--" {
            i += 1;
            break;
        }
        if t.starts_with("--") {
            let name = t.split('=').next().unwrap_or("");
            if !AWK_PLAIN_LONG.contains(&name) {
                // --source, --include, --load, --exec, --file, --profile and their short forms:
                // more code, a library, or a file written.
                return Class::unclear().every(RUNS_CODE);
            }
            if matches!(name, "--field-separator" | "--assign") && !t.contains('=') {
                i += 1;
            }
            i += 1;
            continue;
        }
        match t.chars().nth(1) {
            // A separator or a variable, joined or in the next word.
            Some('F' | 'v') => {
                if t.len() == 2 {
                    i += 1;
                }
            }
            Some('b' | 'c' | 'n' | 'N' | 'P' | 'r' | 's' | 'S' | 'k' | 'C') if t.len() == 2 => {}
            // -f (a file of code), -i (a library, as in -i inplace), -e and -E (code), -l (a
            // library), -o and -p (write a file), -D, -M, -O and the rest.
            _ => return Class::unclear().every(RUNS_CODE),
        }
        i += 1;
    }
    let Some(script) = args.get(i) else { return Class::unclear() };
    let s = &script.text;
    if !script.plain || ["system", "|", ">", "getline", "close(", "fflush", "@load", "@include", "@namespace"].iter().any(|x| s.contains(x)) {
        return Class::unclear();
    }
    Class::look()
}

/// tar's options that run another program: on each checkpoint, to compress, to reach another
/// computer, between volumes, or for each file.
const TAR_RUNS: &[&str] = &["--checkpoint-action", "--use-compress-program", "--rsh-command", "--info-script", "--new-volume-script", "--to-command", "--rmt-command"];

fn tar(args: &[Word]) -> Class {
    let first = args.first().map(|w| w.text.trim_start_matches('-').to_owned()).unwrap_or_default();
    let old_style = args.first().is_some_and(|w| !w.text.starts_with("--")) && (first.contains('I') || first.contains('F'));
    if TAR_RUNS.iter().any(|r| long(args, r, 5)) || short(args, 'I') || short(args, 'F') || old_style {
        return Class::unclear().every(RUNS_CODE);
    }
    let mode = |m: char, long: &str| (args.first().is_some_and(|w| !w.text.starts_with("--")) && first.contains(m)) || has(args, &[long]) || short(args, m);
    if has(args, &["--delete"]) {
        Class::of(&[Effect::Delete])
    } else if mode('x', "--extract") || mode('c', "--create") || mode('r', "--append") || mode('u', "--update") {
        Class::of(&[Effect::Overwrite])
    } else if mode('t', "--list") {
        Class::look()
    } else {
        Class::unclear()
    }
}

fn posix_shell(args: &[Word], depth: u32, f: &mut Found) -> Class {
    let c_at = args.iter().position(|a| a.text == "-c" || (a.text.starts_with('-') && !a.text.starts_with("--") && a.text[1..].chars().all(|c| c.is_ascii_alphabetic()) && a.text.contains('c')));
    if let Some(i) = c_at {
        return match args.get(i + 1) {
            Some(code) if code.plain => nested(&code.text, Shell::Posix, depth, f),
            _ => Class::unclear().every(RUNS_CODE),
        };
    }
    match positional(args).first() {
        Some(script) => {
            let mut c = Class::unclear();
            c.lines.push(("Runs the script".into(), script.text.clone()));
            c
        }
        // No script: it runs whatever text it is given.
        None => Class::unclear().every(RUNS_CODE),
    }
}

fn powershell(args: &[Word], depth: u32, f: &mut Found) -> Class {
    let mut c = Class::default();
    if let Some(i) = ps_param(args, "executionpolicy", 2).or_else(|| args.iter().position(|a| a.text.eq_ignore_ascii_case("-ep"))) {
        if args.get(i + 1).is_some_and(|v| matches!(v.text.to_lowercase().as_str(), "bypass" | "unrestricted")) {
            c = c.every(SECURITY);
        }
    }
    if args.iter().any(|a| matches!(a.text.to_lowercase().as_str(), "-e" | "-ec" | "-en" | "-enc" | "-enco" | "-encod" | "-encode" | "-encoded" | "-encodedcommand" | "-encodeda" | "-encodedarguments")) {
        return c.and(Class::unclear()).refuse(ENCODED);
    }
    if let Some(i) = args.iter().position(|a| {
        let t = a.text.to_lowercase();
        t == "-c" || (t.len() >= 3 && "-command".starts_with(&t))
    }) {
        let rest = &args[i + 1..];
        if rest.is_empty() || rest[0].text == "-" {
            return c.and(Class::unclear()).every(RUNS_CODE);
        }
        if rest.iter().all(|w| w.plain) {
            let code = rest.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            return c.and(nested(&code, Shell::PowerShell, depth, f));
        }
        return c.and(Class::unclear()).every(RUNS_CODE);
    }
    if ps_param(args, "file", 1).is_some() {
        return c.and(Class::unclear());
    }
    // Anything else is a command or a script to run, or text from its input.
    c.and(Class::unclear()).every(RUNS_CODE)
}

fn interpreter(name: &str, args: &[Word]) -> Class {
    if args.is_empty() || args.iter().any(|a| a.text == "-") {
        return Class::unclear().every(RUNS_CODE);
    }
    if matches!(args[0].text.as_str(), "-V" | "-v" | "--version" | "--help" | "-h") && args.len() == 1 {
        return Class::look();
    }
    let inline = match name {
        "python" | "python3" | "python2" | "py" | "ipython" => short(args, 'c'),
        "node" | "nodejs" | "bun" => has(args, &["-e", "--eval", "-p", "--print"]) || short(args, 'e') || short(args, 'p'),
        "ruby" | "perl" => short(args, 'e') || short(args, 'E'),
        "php" => short(args, 'r'),
        "deno" => args.first().is_some_and(|a| a.text == "eval"),
        "osascript" | "groovy" => short(args, 'e'),
        _ => false,
    };
    if inline {
        return Class::unclear().every(RUNS_CODE);
    }
    if let Some(i) = args.iter().position(|a| a.text == "-m") {
        if let Some(m) = args.get(i + 1) {
            if m.text == "pip" {
                return packages("pip", &args[i + 2..]);
            }
            let mut c = Class::unclear();
            c.lines.push(("Runs the module".into(), m.text.clone()));
            return c;
        }
    }
    match positional(args).first() {
        Some(s) => {
            let mut c = Class::unclear();
            c.lines.push(("Runs the script".into(), s.text.clone()));
            c
        }
        None => Class::unclear().every(RUNS_CODE),
    }
}

fn git(args: &[Word]) -> Class {
    use Effect::*;
    let mut i = 0;
    while i < args.len() && args[i].text.starts_with('-') {
        let t = args[i].text.as_str();
        match t {
            "-C" | "--git-dir" | "--work-tree" | "--namespace" => i += 2,
            "-c" | "--config-env" => return Class::unclear().every("it sets git's settings for this command, which can make git run other programs"),
            _ if t.starts_with("--exec-path") || t.starts_with("--config-env") => return Class::unclear().every("it sets git's settings for this command, which can make git run other programs"),
            "--version" | "--help" | "-h" => return Class::look(),
            _ => i += 1,
        }
    }
    let Some(sub) = args.get(i) else { return Class::look() };
    let sub = sub.text.to_lowercase();
    let rest = &args[(i + 1).min(args.len())..];
    let rpos: Vec<String> = positional(rest).iter().map(|w| w.text.to_lowercase()).collect();
    let first = rpos.first().map(String::as_str);
    let mut c = match sub.as_str() {
        "status" | "log" | "diff" | "show" | "blame" | "annotate" | "shortlog" | "describe" | "rev-parse" | "rev-list" | "ls-files" | "ls-tree" | "cat-file" | "whatchanged" | "version" | "help" | "show-ref" | "for-each-ref" | "name-rev" | "merge-base" | "cherry" | "count-objects" | "check-ignore" | "check-attr" | "var" | "verify-commit" | "verify-tag" | "show-branch" | "range-diff" | "request-pull" | "fsck" => Class::look(),
        "grep" if has_start(rest, &["-o", "--open-files-in-pager"]) && !has(rest, &["--only-matching"]) => Class::unclear(),
        "grep" => Class::look(),
        "reflog" => match first {
            None | Some("show") => Class::look(),
            _ => Class::of(&[Delete]),
        },
        "config" => {
            let reads = has(rest, &["--get", "--get-all", "--get-regexp", "--list", "-l", "--show-origin", "--show-scope", "--name-only"]) || matches!(first, Some("get" | "list"));
            if reads && !has(rest, &["--add", "--unset", "--unset-all", "--replace-all", "--rename-section", "--remove-section", "-e", "--edit"]) {
                Class::look()
            } else {
                let risky = ["alias.", "pager", "editor", "sshcommand", "hookspath", "fsmonitor", "credential", "filter.", "diff.", "core.", "url.", "include.", "includeif.", "gpg.", "merge.", "remote.", "sequence.", "init.", "uploadpack", "receivepack", "protocol.", "http.", "safe.", "submodule.", "difftool.", "mergetool.", "browser.", "web.", "instaweb."];
                let c = Class::of(&[Change]);
                if rest.iter().any(|w| risky.iter().any(|r| w.text.to_lowercase().contains(r))) {
                    c.every("it sets a git setting that can make git run another program or send elsewhere")
                } else {
                    c
                }
            }
        }
        "branch" => {
            if short(rest, 'd') || short(rest, 'D') || long(rest, "--delete", 4) {
                Class::of(&[Delete])
            } else if short(rest, 'f') || short(rest, 'M') || short(rest, 'C') || long(rest, "--force", 4) {
                Class::of(&[Overwrite])
            } else if short(rest, 'm') || short(rest, 'c') || short(rest, 'u') || ["--move", "--copy", "--unset-upstream", "--edit-description", "--set-upstream-to", "--track", "--no-track"].iter().any(|o| long(rest, o, 4)) {
                Class::of(&[Change])
            } else if !rpos.is_empty() && !has(rest, &["--list", "-l", "--contains", "--merged", "--no-merged", "--points-at"]) {
                Class::of(&[Make])
            } else {
                Class::look()
            }
        }
        "tag" => {
            if short(rest, 'd') || long(rest, "--delete", 4) {
                Class::of(&[Delete])
            } else if rpos.is_empty() || has_cs(rest, &["-l"]) || ["--list", "--contains", "--points-at"].iter().any(|o| long(rest, o, 4)) {
                Class::look()
            } else if short(rest, 'f') || long(rest, "--force", 4) {
                Class::of(&[Overwrite])
            } else if short(rest, 's') || short(rest, 'u') || long(rest, "--sign", 4) || long(rest, "--local-user", 4) {
                Class::of(&[Make, Sign])
            } else {
                Class::of(&[Make])
            }
        }
        "remote" => match first {
            None | Some("show" | "get-url") => Class::look(),
            Some("add" | "set-url" | "rename" | "set-head" | "set-branches") => Class::of(&[Change]),
            Some("remove" | "rm" | "prune") => Class::of(&[Delete]),
            Some("update") => Class::of(&[Act]),
            _ => Class::unclear(),
        },
        "stash" => match first {
            Some("list" | "show") => Class::look(),
            Some("drop" | "clear") => Class::of(&[Delete]),
            Some("branch") => Class::of(&[Make]),
            _ => Class::of(&[Change]),
        },
        "worktree" => match first {
            Some("list") => Class::look(),
            Some("add") => Class::of(&[Make]),
            Some("remove" | "prune") => Class::of(&[Delete]),
            _ => Class::of(&[Change]),
        },
        "commit" if short(rest, 'S') || has_start(rest, &["--gpg-sign"]) => Class::of(&[Change, Sign]),
        "add" | "commit" | "merge" | "rebase" | "cherry-pick" | "revert" | "mv" | "apply" | "am" | "notes" | "bisect" | "submodule" | "gc" | "repack" | "maintenance" | "sparse-checkout" | "lfs" => Class::of(&[Change]),
        "pull" => Class::of(&[Change, Act]),
        "fetch" => Class::of(&[Act]),
        "switch" if short(rest, 'f') || short(rest, 'C') || ["--force", "--discard-changes", "--force-create"].iter().any(|o| long(rest, o, 4)) => Class::of(&[Overwrite]),
        "switch" => Class::of(&[Change]),
        "checkout" if has_cs(rest, &["--", "."]) || short(rest, 'f') || short(rest, 'B') || short(rest, 'p') || ["--force", "--ours", "--theirs", "--patch", "--pathspec-from-file", "--overlay"].iter().any(|o| long(rest, o, 4)) => Class::of(&[Overwrite]),
        // A new branch, or one branch by a plain name, keeps the edits. Anything else may be
        // files, whose edits it throws away: `git checkout src/app.rs`.
        "checkout" if short(rest, 'b') || long(rest, "--orphan", 4) => Class::of(&[Change]),
        "checkout" if rpos.len() <= 1 && rpos.iter().all(|r| r == "-" || !r.contains(['.', '/', '\\', '*', '?', '[', ':'])) => Class::of(&[Change]),
        "checkout" => Class::of(&[Overwrite]),
        "restore" => Class::of(&[Overwrite]),
        "reset" if ["--hard", "--keep", "--merge"].iter().any(|o| long(rest, o, 4)) => Class::of(&[Overwrite]),
        "reset" => Class::of(&[Change]),
        "init" | "clone" | "format-patch" | "bundle" => Class::of(&[Make]),
        "archive" if has_start(rest, &["-o", "--output"]) => Class::of(&[Overwrite]),
        "archive" => Class::look(),
        "clean" if short(rest, 'n') || has(rest, &["--dry-run"]) => Class::look(),
        "clean" | "rm" | "prune" => Class::of(&[Delete]),
        "push" => {
            let mut c = Class::of(&[Send]);
            if short(rest, 'f') || ["--force", "--force-with-lease", "--force-if-includes", "--mirror", "--prune"].iter().any(|o| long(rest, o, 4)) || rpos.iter().any(|r| r.starts_with('+')) {
                c.add(Overwrite);
            }
            if short(rest, 'd') || long(rest, "--delete", 4) || long(rest, "--mirror", 4) || rpos.iter().any(|r| r.starts_with(':')) {
                c.add(Delete);
            }
            c
        }
        "send-email" | "imap-send" => Class::of(&[Send]),
        "ls-remote" => Class::of(&[Act]),
        _ => {
            // Perhaps an alias, which may run anything.
            let mut c = Class::unclear();
            c.lines.push(("Not known to only look".into(), format!("git {sub}")));
            c
        }
    };
    if has_start(rest, &["--output", "--output-directory"]) && !c.effects.contains(&Overwrite) {
        c.effects.retain(|e| *e != Look);
        c.add(Overwrite);
    }
    if has(rest, &["--ext-diff"]) || has_start(rest, &["--upload-pack", "--receive-pack", "--exec"]) {
        c = c.with(Unclear).every("it makes git run another program");
    }
    c
}

fn cargo(args: &[Word]) -> Class {
    use Effect::*;
    let sub = args.iter().find(|a| !a.text.starts_with('-') && !a.text.starts_with('+')).map(|a| a.text.to_lowercase());
    match sub.as_deref() {
        None => Class::look(),
        Some("version" | "metadata" | "tree" | "locate-project" | "pkgid" | "verify-project" | "help" | "read-manifest" | "report") => Class::look(),
        Some("search" | "info") => Class::of(&[Act]),
        Some("build" | "b" | "check" | "c" | "test" | "t" | "run" | "r" | "bench" | "clippy" | "doc" | "d" | "fmt" | "fix" | "update" | "add" | "remove" | "rm" | "vendor" | "generate-lockfile" | "fetch" | "package" | "miri" | "nextest" | "expand" | "llvm-cov" | "udeps" | "deny" | "audit") => Class::of(&[Change]),
        Some("new" | "init") => Class::of(&[Make]),
        Some("clean") => Class::of(&[Delete]),
        Some("publish" | "login" | "logout" | "owner" | "yank") => Class::of(&[Send]),
        Some("install" | "uninstall" | "binstall") => Class::of(&[Change]).every(INSTALL),
        Some(_) => Class::unclear(),
    }
}

fn npm(args: &[Word]) -> Class {
    use Effect::*;
    let sub = args.iter().find(|a| !a.text.starts_with('-')).map(|a| a.text.to_lowercase());
    match sub.as_deref() {
        None => Class::look(),
        Some("ls" | "list" | "ll" | "la" | "why" | "explain" | "root" | "prefix" | "bin" | "help" | "version") => Class::look(),
        Some("config") if has(args, &["get", "list", "ls"]) => Class::look(),
        Some("view" | "v" | "info" | "show" | "outdated" | "search" | "s" | "find") => Class::of(&[Act]),
        Some("audit") if !has(args, &["fix"]) => Class::of(&[Act]),
        // exec and x fetch a package from outside when it is not there, and run it.
        Some("exec" | "x") => Class::of(&[Change]).every(INSTALL),
        Some("test" | "t" | "tst" | "run" | "run-script" | "start" | "build" | "rebuild" | "pack" | "dev" | "lint" | "format" | "stop" | "restart") => Class::of(&[Change]),
        Some("init") if positional(args).len() <= 1 => Class::of(&[Make]),
        Some("install" | "i" | "add" | "ci" | "update" | "up" | "upgrade" | "uninstall" | "remove" | "rm" | "un" | "dedupe" | "prune" | "link" | "import" | "create" | "init" | "dlx" | "audit") => Class::of(&[Change]).every(INSTALL),
        Some("publish" | "unpublish" | "deprecate" | "login" | "adduser" | "logout" | "owner" | "access" | "token" | "dist-tag") => Class::of(&[Send]),
        Some(_) => Class::unclear(),
    }
}

fn packages(name: &str, args: &[Word]) -> Class {
    use Effect::*;
    if name == "pacman" {
        // pacman says what to do with its first flag: -Q asks, -S, -R and -U change.
        return match args.first().map(|a| a.text.as_str()) {
            Some(a) if a.starts_with("-Q") || a.starts_with("-Ss") || a.starts_with("-Si") => Class::look(),
            _ => Class::of(&[Change]).every(INSTALL),
        };
    }
    let sub = args.iter().find(|a| !a.text.starts_with('-')).map(|a| a.text.to_lowercase());
    let words: Vec<String> = positional(args).iter().map(|w| w.text.to_lowercase()).collect();
    let second = words.get(1).map(String::as_str);
    match sub.as_deref() {
        None => Class::look(),
        // `conda env remove`, `poetry env remove`: deletes an environment. `pip config set`: a
        // setting that stays.
        Some("env") if matches!(second, Some("remove" | "rm" | "delete")) => Class::of(&[Delete]),
        Some("env") if matches!(second, Some("create" | "use" | "update" | "config" | "activate")) => Class::of(&[Change]).every(INSTALL),
        Some("config") if matches!(second, Some("set" | "unset" | "edit" | "add" | "remove" | "append" | "prepend")) || has(args, &["--set", "--add", "--remove", "--append", "--prepend", "--remove-key"]) => Class::of(&[Change]).every(SETTINGS),
        Some("list" | "show" | "freeze" | "check" | "help" | "info" | "outdated" | "query" | "policy" | "config" | "env" | "doctor" | "which" | "version" | "export") => Class::look(),
        Some("search" | "view") => Class::of(&[Act]),
        Some("install" | "i" | "add" | "remove" | "uninstall" | "upgrade" | "update" | "sync" | "reinstall" | "purge" | "autoremove" | "download" | "default" | "use" | "toolchain" | "target" | "component" | "create" | "lock" | "self") => Class::of(&[Change]).every(INSTALL),
        Some(_) => Class::unclear(),
    }
}

fn go(args: &[Word]) -> Class {
    use Effect::*;
    match args.first().map(|a| a.text.to_lowercase()).as_deref() {
        None | Some("version" | "env" | "list" | "doc" | "help") => Class::look(),
        Some("build" | "test" | "run" | "vet" | "fmt" | "generate" | "mod" | "clean" | "work" | "fix" | "tool") => Class::of(&[Change]),
        Some("get" | "install") => Class::of(&[Change]).every(INSTALL),
        Some(_) => Class::unclear(),
    }
}

fn dotnet(args: &[Word]) -> Class {
    use Effect::*;
    let first = args.first().map(|a| a.text.to_lowercase());
    match first.as_deref() {
        None | Some("--info" | "--list-sdks" | "--list-runtimes" | "list" | "help") => Class::look(),
        Some("build" | "test" | "run" | "restore" | "publish" | "pack" | "clean" | "format" | "watch" | "msbuild") => Class::of(&[Change]),
        Some("new") => Class::of(&[Make]),
        Some("nuget") if has(args, &["push", "delete"]) => Class::of(&[Send]),
        Some("tool" | "add" | "workload" | "remove") => Class::of(&[Change]).every(INSTALL),
        Some(_) => Class::unclear(),
    }
}

// ---------------------------------------------------------------------------------------------
// PowerShell's cmdlets.

/// The cmdlet an alias stands for, in lower case.
fn ps_alias(name: &str) -> &str {
    match name {
        "ls" | "dir" | "gci" => "get-childitem",
        "cat" | "gc" | "type" => "get-content",
        "rm" | "del" | "erase" | "rd" | "rmdir" | "ri" => "remove-item",
        "cp" | "copy" | "cpi" => "copy-item",
        "mv" | "move" | "mi" => "move-item",
        "ren" | "rni" => "rename-item",
        "ni" => "new-item",
        "md" | "mkdir" => "mkdir",
        "echo" | "write" => "write-output",
        "pwd" | "gl" => "get-location",
        "cd" | "sl" | "chdir" => "set-location",
        "pushd" => "push-location",
        "popd" => "pop-location",
        "sls" => "select-string",
        "select" => "select-object",
        "where" | "?" => "where-object",
        "foreach" | "%" => "foreach-object",
        "sort" => "sort-object",
        "measure" => "measure-object",
        "ft" => "format-table",
        "fl" => "format-list",
        "fw" => "format-wide",
        "group" => "group-object",
        "compare" | "diff" => "compare-object",
        "tee" => "tee-object",
        "iwr" | "curl" | "wget" => "invoke-webrequest",
        "irm" => "invoke-restmethod",
        "iex" => "invoke-expression",
        "icm" => "invoke-command",
        "ii" => "invoke-item",
        "sc" => "set-content",
        "ac" => "add-content",
        "clc" => "clear-content",
        "kill" | "spps" => "stop-process",
        "ps" | "gps" => "get-process",
        "start" | "saps" => "start-process",
        "gsv" => "get-service",
        "sasv" => "start-service",
        "spsv" => "stop-service",
        "gi" => "get-item",
        "gp" => "get-itemproperty",
        "sp" => "set-itemproperty",
        "gm" => "get-member",
        "gcm" => "get-command",
        "gal" => "get-alias",
        "gv" => "get-variable",
        "sv" | "set" => "set-variable",
        "h" | "history" | "ghy" => "get-history",
        "r" | "ihy" => "invoke-history",
        "cls" | "clear" => "clear-host",
        "man" | "help" => "get-help",
        "gdr" => "get-psdrive",
        "ndr" => "new-psdrive",
        "ipmo" => "import-module",
        "nal" => "new-alias",
        "epcsv" => "export-csv",
        "ipcsv" => "import-csv",
        "oh" => "out-host",
        "rvpa" => "resolve-path",
        "gu" => "get-unique",
        "ogv" => "out-gridview",
        "sajb" => "start-job",
        "gjb" => "get-job",
        "rcjb" => "receive-job",
        "gwmi" => "get-wmiobject",
        "gcim" => "get-ciminstance",
        _ => name,
    }
}

/// What a cmdlet does, or `None` when the name is not a cmdlet (an outside program, then).
fn ps_cmdlet(name: &str, args: &[Word], depth: u32, f: &mut Found) -> Option<Class> {
    use Effect::*;
    let cmd = ps_alias(name);
    if !cmd.contains('-') && cmd != "mkdir" {
        return None;
    }
    let p = |n: &str, min: usize| ps_param(args, n, min).is_some();
    let (verb, _) = cmd.split_once('-').unwrap_or((cmd, ""));
    Some(match cmd {
        "mkdir" => Class::of(&[Make]),
        "remove-variable" | "clear-variable" | "clear-history" | "clear-host" | "remove-alias" | "remove-job" | "remove-psbreakpoint" | "remove-typedata" | "remove-module" => Class::look(),
        "remove-item" | "clear-recyclebin" | "remove-itemproperty" => Class::of(&[Delete]),
        "clear-content" | "clear-item" | "clear-itemproperty" => Class::of(&[Overwrite]),
        "set-content" => Class::of(&[Overwrite]),
        "add-content" => Class::of(&[Change]),
        "out-file" | "export-csv" | "export-clixml" | "export-alias" => {
            if p("append", 1) {
                Class::of(&[Change])
            } else if p("noclobber", 3) {
                Class::of(&[Make])
            } else {
                Class::of(&[Overwrite])
            }
        }
        "tee-object" => {
            if p("variable", 1) {
                Class::look()
            } else if p("append", 1) {
                Class::of(&[Change])
            } else {
                Class::of(&[Overwrite])
            }
        }
        "copy-item" => Class::of(&[Overwrite]),
        "move-item" if p("force", 1) => Class::of(&[Change, Overwrite]),
        "move-item" | "rename-item" => Class::of(&[Change]),
        "new-item" if p("force", 1) => Class::of(&[Overwrite]),
        "new-item" | "new-temporaryfile" => Class::of(&[Make]),
        "set-variable" | "new-variable" | "set-alias" | "new-alias" | "import-alias" => Class::unclear().every(ENV),
        "set-location" | "push-location" | "pop-location" | "set-strictmode" | "set-psdebug" | "start-sleep" | "wait-job" | "receive-job" | "wait-process" | "wait-event" => Class::look(),
        "set-itemproperty" | "new-itemproperty" | "rename-itemproperty" | "set-item" | "new-psdrive" | "set-date" | "set-timezone" | "write-eventlog" | "set-clipboard" | "set-culture" | "set-winsystemlocale" => Class::of(&[Change]),
        "set-executionpolicy" | "set-acl" | "set-mppreference" | "add-mppreference" | "remove-mppreference" | "set-netfirewallprofile" | "set-netfirewallrule" | "new-netfirewallrule" | "remove-netfirewallrule" | "set-authenticodesignature" | "unblock-file" | "set-localuser" | "new-localuser" | "add-localgroupmember" => Class::of(&[Change]).every(SECURITY),
        "invoke-webrequest" | "invoke-restmethod" | "start-bitstransfer" | "send-mailmessage" | "test-netconnection" | "test-connection" | "resolve-dnsname" | "new-pssession" | "enter-pssession" | "out-printer" | "new-webserviceproxy" | "invoke-wmimethod" | "invoke-cimmethod" => {
            let mut c = Class::of(&[Send]);
            c.lines.push(("Sends out".into(), format!("{cmd} reaches another computer")));
            c
        }
        "invoke-expression" => {
            let base = Class::unclear().every(RUNS_CODE);
            if !args.is_empty() && args.iter().all(|a| a.plain) {
                let code = args.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ");
                base.and(nested(&code, Shell::PowerShell, depth, f))
            } else {
                base
            }
        }
        "invoke-command" if p("computername", 2) || p("session", 1) || p("hostname", 2) || p("vmname", 2) => Class::of(&[Send]),
        "invoke-command" | "start-job" | "start-threadjob" => Class::unclear().every(RUNS_CODE),
        "invoke-item" => Class::unclear().every("it opens the file with whatever program the computer picks"),
        "invoke-history" => Class::unclear().every(RUNS_CODE),
        "start-process" => {
            let c = Class::unclear().every("it starts another program, which can do anything");
            match ps_param(args, "verb", 2) {
                Some(i) if args.get(i + 1).is_some_and(|v| v.text.eq_ignore_ascii_case("runas")) => c.every(ADMIN),
                _ if args.iter().any(|a| a.text.to_lowercase().starts_with("-verb:runas")) => c.every(ADMIN),
                _ => c,
            }
        }
        "stop-process" | "stop-service" | "restart-service" | "suspend-service" => Class::of(&[Change]).every(STOP),
        "stop-computer" | "restart-computer" => Class::unclear().refuse(SHUTDOWN),
        "start-service" | "set-service" | "new-service" | "remove-service" => Class::of(&[Change]).every(SERVICE),
        "install-module" | "install-package" | "install-script" | "update-module" | "install-psresource" | "save-module" | "update-help" | "install-windowsfeature" | "enable-windowsoptionalfeature" | "add-appxpackage" => Class::of(&[Change]).every(INSTALL),
        "import-module" => Class::unclear(),
        "add-type" => Class::unclear().every(RUNS_CODE),
        "convertto-securestring" if p("asplaintext", 2) => Class::unclear().refuse(PASSWORD),
        "get-credential" | "read-host" => Class::unclear(),
        "new-object" if p("comobject", 2) => Class::unclear().every("it starts a COM object, which can do anything"),
        "new-object" => Class::unclear(),
        "foreach-object" => {
            // A block is read as commands on its own; a name instead calls a method on each item.
            let named = p("membername", 1) || args.iter().any(|a| a.plain && !a.text.starts_with('-'));
            if named {
                let mut c = Class::unclear();
                c.lines.push(("Calls a method".into(), format!("ForEach-Object {}", args.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" "))));
                c
            } else {
                Class::look()
            }
        }
        "out-string" | "out-host" | "out-null" | "out-default" | "out-gridview" => Class::look(),
        "write-output" | "write-host" | "write-verbose" | "write-warning" | "write-error" | "write-debug" | "write-information" | "write-progress" => Class::look(),
        "import-csv" | "import-clixml" | "import-localizeddata" | "import-powershelldatafile" => Class::look(),
        _ if verb.starts_with("register") => Class::of(&[Change]).every(SCHEDULE),
        _ if matches!(verb, "disable" | "enable") => Class::of(&[Change]).every(SETTINGS),
        _ if verb == "remove" || verb == "uninstall" => Class::of(&[Delete]),
        _ if verb == "connect" => Class::of(&[Send]),
        _ if matches!(verb, "get" | "test" | "select" | "measure" | "format" | "compare" | "resolve" | "split" | "join" | "group" | "sort" | "where" | "convertto" | "convertfrom" | "convert" | "find" | "show" | "trace" | "search") => Class::look(),
        _ => {
            let mut c = Class::unclear();
            c.lines.push(("Not known to only look".into(), format!("{cmd} is not a cmdlet known to only look")));
            c
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sed_scripts_that_only_print() {
        for s in ["1,20p", "s/a/b/g", "/x/d", "$!N;P;D", "s|a|b|2p", "y/abc/xyz/", "10q", "/^#/!p"] {
            assert!(safe_sed(s), "{s}");
        }
        for s in ["s/a/b/w out.txt", "s/a/b/e", "w out", "1e rm -rf x", "r /etc/passwd\nw x", "s/a/b"] {
            assert!(!safe_sed(s), "{s}");
        }
    }
}
