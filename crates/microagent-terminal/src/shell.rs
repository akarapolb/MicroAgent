//! Reading a command line as its shell would, far enough to find every command it runs: those
//! after `;`, `&&`, `||`, `|` and `&`, and those hidden inside another, in `$( )`, backticks,
//! `<( )`, PowerShell's `$( )`, `@( )`, `( )` and `{ }`. Plain text work, no shell is started.
//!
//! It is careful rather than complete: anything it cannot read for sure is listed in
//! [`Parsed::unclear`], and the call then asks.

/// Which shell runs the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// `sh`, `bash`, `zsh` and the like, Git Bash on Windows included.
    Posix,
    /// Windows PowerShell 5.1 or PowerShell 7.
    PowerShell,
}

impl Shell {
    pub fn name(self) -> &'static str {
        match self {
            Shell::Posix => "posix",
            Shell::PowerShell => "powershell",
        }
    }

    /// The shell with this name: `posix`, `sh`, `bash`, `zsh`, `powershell` or `pwsh`.
    pub fn from_name(name: &str) -> Option<Shell> {
        match name.trim().to_lowercase().as_str() {
            "posix" | "sh" | "bash" | "zsh" | "dash" | "ksh" => Some(Shell::Posix),
            "powershell" | "pwsh" | "ps" => Some(Shell::PowerShell),
            _ => None,
        }
    }

    /// As the person is told it.
    pub fn shown(self) -> &'static str {
        match self {
            Shell::Posix => "POSIX shell",
            Shell::PowerShell => "PowerShell",
        }
    }
}

/// How deep commands may hide inside one another before the line counts as not understood.
pub const MAX_DEPTH: u32 = 8;

/// One word of a command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word {
    /// The word with its quotes taken away. An expansion stays as it was written.
    pub text: String,
    /// No expansion in it: the program gets exactly `text`.
    pub plain: bool,
    /// Some of it was in quotes.
    pub quoted: bool,
    /// PowerShell: a `( )` right after a name, as in `$f.Delete()`: a method is called.
    pub call: bool,
}

/// Where a redirection sends or takes text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redir {
    /// `>`: replaces what the file holds.
    Write,
    /// `>>`: adds to the end.
    Append,
    /// `<`: reads it.
    Read,
    /// `2>&1` and the like: from one stream to another, no file.
    Dup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redirect {
    pub kind: Redir,
    pub target: Word,
}

/// One command with its words: a program and what it is given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Simple {
    pub words: Vec<Word>,
    pub redirects: Vec<Redirect>,
    /// 0 at the top; more when it is inside another command.
    pub depth: u32,
    /// It gets another command's output as its input.
    pub piped: bool,
    /// PowerShell: written after `&`, so the first word is a program even when it is quoted.
    pub call_op: bool,
}

impl Simple {
    /// The command as words, for the person.
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = self.words.iter().map(|w| if w.text.contains(' ') || w.text.is_empty() { format!("\"{}\"", w.text) } else { w.text.clone() }).collect();
        for r in &self.redirects {
            let op = match r.kind {
                Redir::Write => ">",
                Redir::Append => ">>",
                Redir::Read => "<",
                Redir::Dup => ">&",
            };
            parts.push(format!("{op} {}", r.target.text));
        }
        parts.join(" ")
    }
}

/// Every command a line runs, in the order found, and what could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub commands: Vec<Simple>,
    /// Each thing that was not understood, in words.
    pub unclear: Vec<String>,
}

impl Parsed {
    fn not_sure(&mut self, why: &str) {
        if !self.unclear.iter().any(|u| u == why) {
            self.unclear.push(why.to_owned());
        }
    }
}

/// Reads a command line.
pub fn parse(line: &str, shell: Shell) -> Parsed {
    let mut out = Parsed::default();
    // PowerShell reads curly quotes as quotes and long dashes as dashes: read them as it does.
    let chars: Vec<char> = line
        .chars()
        .map(|c| match (shell, c) {
            (Shell::PowerShell, '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') => '\'',
            (Shell::PowerShell, '\u{201C}' | '\u{201D}' | '\u{201E}') => '"',
            (Shell::PowerShell, '\u{2013}' | '\u{2014}' | '\u{2015}') => '-',
            _ => c,
        })
        .collect();
    Reader { c: &chars, shell, depth: 0 }.commands(&mut out);
    out
}

/// What text in a nested place is: commands, or only values that may hold commands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Inner {
    Commands,
    Values,
}

struct Reader<'a> {
    c: &'a [char],
    shell: Shell,
    depth: u32,
}

impl Reader<'_> {
    fn at(&self, i: usize) -> Option<char> {
        self.c.get(i).copied()
    }

    /// The text from `a` to `b`, not including `b`.
    fn slice(&self, a: usize, b: usize) -> String {
        self.c[a.min(self.c.len())..b.min(self.c.len())].iter().collect()
    }

    /// Reads nested text, one level deeper.
    fn nested(&self, text: &str, kind: Inner, out: &mut Parsed) {
        if self.depth + 1 > MAX_DEPTH {
            out.not_sure("commands hidden inside one another too deeply");
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        let r = Reader { c: &chars, shell: self.shell, depth: self.depth + 1 };
        match kind {
            Inner::Commands => r.commands(out),
            Inner::Values => r.values(out),
        }
    }

    /// Where the `close` that matches the `open` at `i` is, minding quotes and nesting.
    fn matching(&self, i: usize, open: char, close: char) -> Option<usize> {
        let mut level = 0;
        let mut j = i;
        while j < self.c.len() {
            let ch = self.c[j];
            match (self.shell, ch) {
                (Shell::Posix, '\\') | (Shell::PowerShell, '`') => j += 1,
                (_, '\'') => {
                    j += 1;
                    while j < self.c.len() && self.c[j] != '\'' {
                        if self.shell == Shell::PowerShell && self.c[j] == '\'' && self.at(j + 1) == Some('\'') {
                            j += 1;
                        }
                        j += 1;
                    }
                }
                (_, '"') => {
                    j += 1;
                    while j < self.c.len() && self.c[j] != '"' {
                        if (self.shell == Shell::Posix && self.c[j] == '\\') || (self.shell == Shell::PowerShell && self.c[j] == '`') {
                            j += 1;
                        } else if self.c[j] == '$' && self.at(j + 1) == Some('(') {
                            j = self.matching(j + 1, '(', ')')?;
                        }
                        j += 1;
                    }
                }
                (Shell::Posix, '`') => {
                    j += 1;
                    while j < self.c.len() && self.c[j] != '`' {
                        if self.c[j] == '\\' {
                            j += 1;
                        }
                        j += 1;
                    }
                }
                (Shell::Posix, '#') if j > i && (self.c[j - 1].is_whitespace()) => {
                    while j < self.c.len() && self.c[j] != '\n' {
                        j += 1;
                    }
                    continue;
                }
                (_, c) if c == open => level += 1,
                (_, c) if c == close => {
                    level -= 1;
                    if level == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
            j += 1;
        }
        None
    }

    /// Scans values (a `${ }`, an arithmetic `$(( ))`, a PowerShell hashtable) only for the
    /// commands that may hide in them.
    fn values(&self, out: &mut Parsed) {
        let mut i = 0;
        let mut word = Word::default();
        while i < self.c.len() {
            match self.c[i] {
                '\'' | '"' | '$' | '`' | '{' | '(' | '@' => i = self.piece(i, &mut word, &mut Simple::default(), out),
                _ => i += 1,
            }
        }
    }

    /// Reads commands to the end of the text.
    fn commands(&self, out: &mut Parsed) {
        let mut cmd = Simple { depth: self.depth, ..Simple::default() };
        let mut word = Word { plain: true, ..Word::default() };
        let mut in_word = false;
        let mut i = 0;
        let mut open = 0usize;
        let n = self.c.len();
        let end_word = |cmd: &mut Simple, word: &mut Word, in_word: &mut bool| {
            let w = std::mem::replace(word, Word { plain: true, ..Word::default() });
            if *in_word && (w.quoted || !w.text.is_empty()) {
                cmd.words.push(w);
            }
            *in_word = false;
        };
        let end_cmd = |cmd: &mut Simple, out: &mut Parsed, piped_next: bool, depth: u32| {
            if !cmd.words.is_empty() || !cmd.redirects.is_empty() {
                out.commands.push(std::mem::take(cmd));
            }
            *cmd = Simple { depth, piped: piped_next, ..Simple::default() };
        };
        while i < n {
            let ch = self.c[i];
            let next = self.at(i + 1);
            // Comments.
            if ch == '#' && !in_word {
                while i < n && self.c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if self.shell == Shell::PowerShell && ch == '<' && next == Some('#') {
                end_word(&mut cmd, &mut word, &mut in_word);
                let mut j = i + 2;
                while j + 1 < n && !(self.c[j] == '#' && self.c[j + 1] == '>') {
                    j += 1;
                }
                if j + 1 >= n {
                    out.not_sure("a comment that is not closed");
                    return;
                }
                i = j + 2;
                continue;
            }
            match ch {
                ' ' | '\t' | '\r' => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    i += 1;
                }
                '\n' => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    end_cmd(&mut cmd, out, false, self.depth);
                    i += 1;
                }
                ';' => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    end_cmd(&mut cmd, out, false, self.depth);
                    i += 1;
                }
                '|' => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    if next == Some('|') {
                        end_cmd(&mut cmd, out, false, self.depth);
                        i += 2;
                    } else {
                        end_cmd(&mut cmd, out, true, self.depth);
                        i += if self.shell == Shell::Posix && next == Some('&') { 2 } else { 1 };
                    }
                }
                '&' if next == Some('&') => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    end_cmd(&mut cmd, out, false, self.depth);
                    i += 2;
                }
                '&' if self.shell == Shell::Posix && next == Some('>') => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    let append = self.at(i + 2) == Some('>');
                    i = self.redirect(i + if append { 3 } else { 2 }, if append { Redir::Append } else { Redir::Write }, &mut cmd, out);
                }
                '&' if self.shell == Shell::PowerShell && !in_word && cmd.words.is_empty() => {
                    // The call operator: the next word is the program.
                    cmd.call_op = true;
                    i += 1;
                }
                '&' => {
                    // Runs in the background: the next command starts at once.
                    end_word(&mut cmd, &mut word, &mut in_word);
                    end_cmd(&mut cmd, out, false, self.depth);
                    i += 1;
                }
                '(' if self.shell == Shell::Posix => {
                    // A subshell, a function's `()`, or arithmetic `(( ))`.
                    end_word(&mut cmd, &mut word, &mut in_word);
                    if next == Some('(') {
                        match self.matching(i, '(', ')') {
                            Some(j) => {
                                self.nested(&self.slice(i + 2, j.saturating_sub(1)), Inner::Values, out);
                                i = j + 1;
                            }
                            None => {
                                out.not_sure("a bracket that is not closed");
                                return;
                            }
                        }
                    } else {
                        end_cmd(&mut cmd, out, false, self.depth);
                        open += 1;
                        i += 1;
                    }
                }
                ')' if self.shell == Shell::Posix => {
                    end_word(&mut cmd, &mut word, &mut in_word);
                    if open == 0 && !cmd.words.iter().any(|w| w.plain && w.text == "case") {
                        // `case` patterns end with `)`; any other is a closing bracket with no opening one.
                        if !out.commands.iter().any(|c| c.words.first().is_some_and(|w| w.text == "case")) {
                            out.not_sure("a closing bracket with no opening one");
                        }
                    }
                    open = open.saturating_sub(1);
                    end_cmd(&mut cmd, out, false, self.depth);
                    i += 1;
                }
                '{' | '}' if self.shell == Shell::Posix && !in_word && matches!(next, None | Some(' ' | '\t' | '\n' | ';')) => {
                    // A group's braces: words of their own.
                    end_cmd(&mut cmd, out, false, self.depth);
                    i += 1;
                }
                '<' if self.shell == Shell::Posix && next == Some('(') && !in_word => {
                    i = self.piece(i, &mut word, &mut cmd, out);
                    in_word = true;
                }
                '>' if self.shell == Shell::Posix && next == Some('(') && !in_word => {
                    i = self.piece(i, &mut word, &mut cmd, out);
                    in_word = true;
                }
                '>' | '<' => {
                    // A number just before it names a stream: `2>`.
                    let fd_word = in_word && word.plain && !word.quoted && !word.text.is_empty() && word.text.chars().all(|c| c.is_ascii_digit() || (self.shell == Shell::PowerShell && c == '*'));
                    if in_word && !fd_word {
                        end_word(&mut cmd, &mut word, &mut in_word);
                    } else if fd_word {
                        word = Word { plain: true, ..Word::default() };
                        in_word = false;
                    }
                    if ch == '<' {
                        if self.shell == Shell::PowerShell {
                            out.not_sure("PowerShell does not read a file with <");
                            i += 1;
                        } else if next == Some('<') {
                            if self.at(i + 2) == Some('<') {
                                // A here-string: the next word is text given as input.
                                i = self.redirect(i + 3, Redir::Read, &mut cmd, out);
                                if let Some(r) = cmd.redirects.last_mut() {
                                    r.target.text = String::from("(text)");
                                }
                            } else {
                                // The text after it is not read, but the command before it is.
                                end_cmd(&mut cmd, out, false, self.depth);
                                out.not_sure("a here-document");
                                return;
                            }
                        } else if next == Some('&') {
                            // `<&0` copies a stream; anything else after it is read.
                            i = self.redirect_dup(i + 2, Redir::Read, &mut cmd, out);
                        } else if next == Some('>') {
                            i = self.redirect(i + 2, Redir::Write, &mut cmd, out);
                        } else {
                            i = self.redirect(i + 1, Redir::Read, &mut cmd, out);
                        }
                    } else if next == Some('>') {
                        i = self.redirect(i + 2, Redir::Append, &mut cmd, out);
                    } else if next == Some('&') {
                        // `2>&1` copies a stream, but in bash `>& notes.txt` writes the file.
                        i = self.redirect_dup(i + 2, Redir::Write, &mut cmd, out);
                    } else if next == Some('|') {
                        i = self.redirect(i + 2, Redir::Write, &mut cmd, out);
                    } else {
                        i = self.redirect(i + 1, Redir::Write, &mut cmd, out);
                    }
                }
                _ => {
                    let j = self.piece(i, &mut word, &mut cmd, out);
                    in_word = true;
                    if j == usize::MAX {
                        return;
                    }
                    i = j;
                }
            }
        }
        end_word(&mut cmd, &mut word, &mut in_word);
        end_cmd(&mut cmd, out, false, self.depth);
    }

    /// The word after a redirection: where it goes.
    fn redirect(&self, i: usize, kind: Redir, cmd: &mut Simple, out: &mut Parsed) -> usize {
        self.redirect_to(i, kind, false, cmd, out)
    }

    /// The word after `>&` or `<&`: a stream when it is a number or `-`, else a file.
    fn redirect_dup(&self, i: usize, kind: Redir, cmd: &mut Simple, out: &mut Parsed) -> usize {
        self.redirect_to(i, kind, true, cmd, out)
    }

    fn redirect_to(&self, mut i: usize, kind: Redir, dup: bool, cmd: &mut Simple, out: &mut Parsed) -> usize {
        while matches!(self.at(i), Some(' ' | '\t')) {
            i += 1;
        }
        let mut target = Word { plain: true, ..Word::default() };
        let mut dummy = Simple::default();
        while let Some(ch) = self.at(i) {
            if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>') || (self.shell == Shell::Posix && matches!(ch, '(' | ')')) {
                break;
            }
            let j = self.piece(i, &mut target, &mut dummy, out);
            if j == usize::MAX {
                return self.c.len();
            }
            i = j;
        }
        if target.text.is_empty() {
            out.not_sure("a redirection with nothing after it");
        }
        let kind = if dup && (target.text == "-" || (target.plain && !target.text.is_empty() && target.text.chars().all(|c| c.is_ascii_digit()))) { Redir::Dup } else { kind };
        cmd.redirects.push(Redirect { kind, target });
        i
    }

    /// Reads one piece of a word at `i` into `word`: a plain character, a quoted part, an
    /// expansion, or a nested command (read at once, one level deeper). Gives where the next piece
    /// starts, or `usize::MAX` when the line cannot be read further.
    fn piece(&self, i: usize, word: &mut Word, _cmd: &mut Simple, out: &mut Parsed) -> usize {
        let ch = self.c[i];
        let next = self.at(i + 1);
        let n = self.c.len();
        match (self.shell, ch) {
            (Shell::Posix, '\\') => {
                if let Some(c) = next {
                    if c != '\n' {
                        word.text.push(c);
                    }
                }
                i + 2
            }
            // A backtick at the end of a line joins the next line, written with CRLF or LF.
            (Shell::PowerShell, '`') if next == Some('\r') && self.at(i + 2) == Some('\n') => i + 3,
            (Shell::PowerShell, '`') => {
                if let Some(c) = next {
                    if "0abefnrtuv".contains(c) {
                        // A special character, not the letter.
                        word.plain = false;
                        word.text.push('`');
                    }
                    if c != '\n' {
                        word.text.push(c);
                    }
                }
                i + 2
            }
            (_, '\'') => {
                word.quoted = true;
                let mut j = i + 1;
                loop {
                    match self.at(j) {
                        None => {
                            out.not_sure("a quote that is not closed");
                            return usize::MAX;
                        }
                        Some('\'') if self.shell == Shell::PowerShell && self.at(j + 1) == Some('\'') => {
                            word.text.push('\'');
                            j += 2;
                        }
                        Some('\'') => return j + 1,
                        Some(c) => {
                            word.text.push(c);
                            j += 1;
                        }
                    }
                }
            }
            (_, '"') => {
                word.quoted = true;
                let mut j = i + 1;
                loop {
                    match self.at(j) {
                        None => {
                            out.not_sure("a quote that is not closed");
                            return usize::MAX;
                        }
                        Some('"') if self.shell == Shell::PowerShell && self.at(j + 1) == Some('"') => {
                            word.text.push('"');
                            j += 2;
                        }
                        Some('"') => return j + 1,
                        Some('\\') if self.shell == Shell::Posix => {
                            if let Some(c) = self.at(j + 1) {
                                if !matches!(c, '$' | '`' | '"' | '\\' | '\n') {
                                    word.text.push('\\');
                                }
                                if c != '\n' {
                                    word.text.push(c);
                                }
                            }
                            j += 2;
                        }
                        Some('`') if self.shell == Shell::PowerShell => {
                            if let Some(c) = self.at(j + 1) {
                                if "0abefnrtuv".contains(c) {
                                    word.plain = false;
                                    word.text.push('`');
                                }
                                word.text.push(c);
                            }
                            j += 2;
                        }
                        Some('`') => {
                            j = self.backticks(j, word, out);
                            if j == usize::MAX {
                                return j;
                            }
                        }
                        Some('$') => {
                            j = self.dollar(j, word, out);
                            if j == usize::MAX {
                                return j;
                            }
                        }
                        Some(c) => {
                            word.text.push(c);
                            j += 1;
                        }
                    }
                }
            }
            (Shell::Posix, '`') => self.backticks(i, word, out),
            (_, '$') => self.dollar(i, word, out),
            (Shell::Posix, '<' | '>') => {
                // Process substitution: `<(cmd)` runs cmd.
                match self.matching(i + 1, '(', ')') {
                    Some(j) => {
                        self.nested(&self.slice(i + 2, j), Inner::Commands, out);
                        word.plain = false;
                        word.text.push_str(&self.slice(i, j + 1));
                        j + 1
                    }
                    None => {
                        out.not_sure("a bracket that is not closed");
                        usize::MAX
                    }
                }
            }
            (Shell::PowerShell, '@') if matches!(next, Some('\'' | '"')) && matches!(self.at(i + 2), Some('\n' | '\r')) => {
                // A here-string, to a line that starts with its closing quote and @.
                let q = next.unwrap_or('\'');
                let mut j = i + 2;
                let start = j;
                while j + 1 < n && !(self.c[j] == '\n' && self.c[j + 1] == q && self.at(j + 2) == Some('@')) {
                    j += 1;
                }
                if j + 1 >= n {
                    out.not_sure("a here-string that is not closed");
                    return usize::MAX;
                }
                let body = self.slice(start, j);
                word.quoted = true;
                word.text.push_str(body.trim_start_matches(['\r', '\n']));
                if q == '"' {
                    word.plain = false;
                    self.nested(&body, Inner::Values, out);
                }
                j + 3
            }
            (Shell::PowerShell, '@') if matches!(next, Some('(' | '{')) => {
                let (open, close, kind) = if next == Some('(') { ('(', ')', Inner::Commands) } else { ('{', '}', Inner::Values) };
                match self.matching(i + 1, open, close) {
                    Some(j) => {
                        self.nested(&self.slice(i + 2, j), kind, out);
                        word.plain = false;
                        word.text.push_str(&self.slice(i, j + 1));
                        j + 1
                    }
                    None => {
                        out.not_sure("a bracket that is not closed");
                        usize::MAX
                    }
                }
            }
            (Shell::PowerShell, '(' | '{') => {
                let close = if ch == '(' { ')' } else { '}' };
                match self.matching(i, ch, close) {
                    Some(j) => {
                        self.nested(&self.slice(i + 1, j), Inner::Commands, out);
                        if ch == '(' && !word.text.is_empty() {
                            word.call = true;
                        }
                        word.plain = false;
                        word.text.push_str(&self.slice(i, j + 1));
                        j + 1
                    }
                    None => {
                        out.not_sure("a bracket that is not closed");
                        usize::MAX
                    }
                }
            }
            (Shell::PowerShell, ')' | '}') => {
                out.not_sure("a closing bracket with no opening one");
                i + 1
            }
            (_, c) => {
                word.text.push(c);
                i + 1
            }
        }
    }

    /// POSIX backticks: the command between them runs first.
    fn backticks(&self, i: usize, word: &mut Word, out: &mut Parsed) -> usize {
        let mut j = i + 1;
        let mut inner = String::new();
        while let Some(c) = self.at(j) {
            if c == '`' {
                self.nested(&inner, Inner::Commands, out);
                word.plain = false;
                word.text.push_str(&format!("`{inner}`"));
                return j + 1;
            }
            if c == '\\' {
                if let Some(d) = self.at(j + 1) {
                    if !matches!(d, '`' | '\\' | '$') {
                        inner.push('\\');
                    }
                    inner.push(d);
                }
                j += 2;
                continue;
            }
            inner.push(c);
            j += 1;
        }
        out.not_sure("a backtick that is not closed");
        usize::MAX
    }

    /// An expansion that starts with `$`.
    fn dollar(&self, i: usize, word: &mut Word, out: &mut Parsed) -> usize {
        let next = self.at(i + 1);
        match next {
            Some('(') => {
                let Some(j) = self.matching(i + 1, '(', ')') else {
                    out.not_sure("a bracket that is not closed");
                    return usize::MAX;
                };
                let inner = self.slice(i + 2, j);
                if self.shell == Shell::Posix && inner.starts_with('(') && inner.ends_with(')') {
                    // Arithmetic: values, which may still hold a command.
                    self.nested(&inner[1..inner.len() - 1], Inner::Values, out);
                } else {
                    self.nested(&inner, Inner::Commands, out);
                }
                word.plain = false;
                word.text.push_str(&self.slice(i, j + 1));
                j + 1
            }
            Some('{') => {
                let Some(j) = self.matching(i + 1, '{', '}') else {
                    out.not_sure("a brace that is not closed");
                    return usize::MAX;
                };
                self.nested(&self.slice(i + 2, j), Inner::Values, out);
                word.plain = false;
                word.text.push_str(&self.slice(i, j + 1));
                j + 1
            }
            Some('\'') if self.shell == Shell::Posix => {
                // $'...': escapes that may spell any character.
                let mut j = i + 2;
                while let Some(c) = self.at(j) {
                    if c == '\\' {
                        j += 2;
                        continue;
                    }
                    if c == '\'' {
                        word.plain = false;
                        word.quoted = true;
                        word.text.push_str(&self.slice(i, j + 1));
                        return j + 1;
                    }
                    j += 1;
                }
                out.not_sure("a quote that is not closed");
                usize::MAX
            }
            Some(c) if c.is_alphanumeric() || c == '_' || (self.shell == Shell::Posix && "?#@*!$-".contains(c)) || (self.shell == Shell::PowerShell && "?^$_".contains(c)) => {
                let mut j = i + 1;
                let special = !(c.is_alphanumeric() || c == '_');
                if special {
                    j += 1;
                } else {
                    while let Some(d) = self.at(j) {
                        if d.is_alphanumeric() || d == '_' || (self.shell == Shell::PowerShell && d == ':' && self.at(j + 1).is_some_and(|e| e.is_alphanumeric() || e == '_')) {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                }
                word.plain = false;
                word.text.push_str(&self.slice(i, j));
                j
            }
            _ => {
                word.text.push('$');
                i + 1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(line: &str, shell: Shell) -> Vec<String> {
        parse(line, shell).commands.iter().map(|c| c.words.first().map_or(String::new(), |w| w.text.clone())).collect()
    }

    #[test]
    fn every_command_is_found() {
        assert_eq!(programs("ls; rm a && echo b || cat c | wc -l & sleep 1", Shell::Posix), ["ls", "rm", "echo", "cat", "wc", "sleep"]);
        assert_eq!(programs("echo $(rm -rf x) `curl y` \"$(cat z)\"", Shell::Posix), ["rm", "curl", "cat", "echo"]);
        assert_eq!(programs("diff <(ls a) >(tee b)", Shell::Posix), ["ls", "tee", "diff"]);
        assert_eq!(programs("ls | % { Remove-Item $_ }; Write-Output \"$(iwr x)\"", Shell::PowerShell), ["ls", "Remove-Item", "%", "iwr", "Write-Output"]);
        assert_eq!(programs("echo hi # ; rm x", Shell::Posix), ["echo"]);
        assert_eq!(programs("echo 'a;b' \"c|d\" e\\;f", Shell::Posix), ["echo"]);
    }

    #[test]
    fn quotes_are_taken_away_as_the_shell_would() {
        let p = parse("r''m \"-\"rf x", Shell::Posix);
        assert_eq!(p.commands[0].words[0].text, "rm");
        assert!(p.commands[0].words[0].plain);
        let p = parse("Remove`-Item x", Shell::PowerShell);
        assert_eq!(p.commands[0].words[0].text, "Remove-Item");
        let p = parse("$'\\x72m' x", Shell::Posix);
        assert!(!p.commands[0].words[0].plain);
    }

    #[test]
    fn redirections_are_read() {
        let p = parse("echo a > out.txt 2>&1 >>log <in", Shell::Posix);
        let kinds: Vec<(Redir, String)> = p.commands[0].redirects.iter().map(|r| (r.kind, r.target.text.clone())).collect();
        assert_eq!(kinds, [(Redir::Write, "out.txt".into()), (Redir::Dup, "1".into()), (Redir::Append, "log".into()), (Redir::Read, "in".into())]);
        let p = parse("Get-Date *> x.txt", Shell::PowerShell);
        assert_eq!(p.commands[0].redirects[0].kind, Redir::Write);
        assert_eq!(p.commands[0].words.len(), 1);
    }

    #[test]
    fn what_cannot_be_read_is_unclear() {
        assert!(!parse("echo 'open", Shell::Posix).unclear.is_empty());
        assert!(!parse("cat <<EOF\nhi\nEOF", Shell::Posix).unclear.is_empty());
        assert!(!parse("echo $(ls", Shell::Posix).unclear.is_empty());
        let deep = "echo $(".repeat(12) + &")".repeat(12);
        assert!(!parse(&deep, Shell::Posix).unclear.is_empty());
    }
}
