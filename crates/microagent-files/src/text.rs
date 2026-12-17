//! Work on a file's text that needs no file system: cutting it in parts, telling two texts apart,
//! and making an edit. A driver may use these too.

/// The most characters one part of a file holds. A longer file comes back in parts.
pub const PART_CHARS: usize = 16_000;

/// One part of a file's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The first and last line in it, counted from 1.
    pub first: usize,
    pub last: usize,
    pub text: String,
}

/// A file's text cut in parts of at most [`PART_CHARS`] characters, at the end of a line where it
/// can. An empty text is one empty part.
pub fn parts(text: &str) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut cur = String::new();
    let mut cur_chars = 0;
    let mut first = 1;
    let mut line_no = 0;
    for line in text.split_inclusive('\n') {
        line_no += 1;
        let n = line.chars().count();
        if cur_chars + n > PART_CHARS && !cur.is_empty() {
            out.push(Part { first, last: line_no - 1, text: std::mem::take(&mut cur) });
            cur_chars = 0;
            first = line_no;
        }
        if n > PART_CHARS {
            // One line longer than a part: cut it, and every piece names the same line.
            let chars: Vec<char> = line.chars().collect();
            for piece in chars.chunks(PART_CHARS) {
                out.push(Part { first: line_no, last: line_no, text: piece.iter().collect() });
            }
            first = line_no + 1;
            continue;
        }
        cur.push_str(line);
        cur_chars += n;
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(Part { first, last: line_no.max(first), text: cur });
    }
    out
}

/// A short fingerprint of a text, the same on every computer (64-bit FNV-1a, in hex). Not for
/// security: only to see that a text is the one read before.
pub fn fingerprint(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The text after an edit: `old` replaced by `new`. `old` must be found exactly once, or with
/// `all`, at least once; otherwise the edit is not made and the reason says why.
pub fn apply_edit(text: &str, old: &str, new: &str, all: bool) -> Result<String, String> {
    if old.is_empty() {
        return Err("the text to replace is empty".into());
    }
    let n = text.matches(old).count();
    match (n, all) {
        (0, _) => Err("the text to replace is not in the file; read it again and copy the text exactly".into()),
        (1, _) | (_, true) => Ok(text.replace(old, new)),
        (n, false) => Err(format!("the text to replace is in the file {n} times; give more of the text around it so it is found once, or set all")),
    }
}

/// The lines a driver puts at the top of a result, such as `Version: 7` and `Undo: u3`: their
/// values by name, and the rest of the text.
pub(crate) fn header(text: &str) -> (Vec<(String, String)>, String) {
    let mut found = Vec::new();
    let mut rest = text;
    loop {
        let (line, after) = match rest.split_once('\n') {
            Some((l, a)) => (l, a),
            None => (rest, ""),
        };
        let Some((name, value)) = line.split_once(':') else { break };
        if !matches!(name.trim(), "Version" | "Undo") || value.trim().is_empty() {
            break;
        }
        found.push((name.trim().to_owned(), value.trim().to_owned()));
        rest = after;
        if after.is_empty() {
            break;
        }
    }
    (found, rest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_are_cut_at_lines() {
        let line = format!("{}\n", "x".repeat(99));
        let text = line.repeat(400); // 40 000 characters
        let p = parts(&text);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].first, p[0].last), (1, 160));
        assert_eq!((p[1].first, p[2].last), (161, 400));
        assert_eq!(p.iter().map(|x| x.text.as_str()).collect::<String>(), text, "nothing is lost");
        assert_eq!(parts("").len(), 1);
        assert_eq!(parts("a\nb").last().unwrap().last, 2);
        let long = "y".repeat(PART_CHARS * 2 + 5);
        let q = parts(&format!("a\n{long}\nb\n"));
        assert_eq!(q.len(), 5);
        assert!(q.iter().all(|x| x.text.chars().count() <= PART_CHARS));
    }

    #[test]
    fn edits_need_the_text_once() {
        assert_eq!(apply_edit("a b a", "b", "c", false).unwrap(), "a c a");
        assert!(apply_edit("a b a", "a", "c", false).is_err());
        assert_eq!(apply_edit("a b a", "a", "c", true).unwrap(), "c b c");
        assert!(apply_edit("a", "z", "c", false).is_err());
        assert_ne!(fingerprint("a"), fingerprint("b"));
    }

    #[test]
    fn the_driver_header_is_read_and_taken_off() {
        let (h, rest) = header("Version: 7\nUndo: u3\nDone.");
        assert_eq!(h, vec![("Version".into(), "7".into()), ("Undo".into(), "u3".into())]);
        assert_eq!(rest, "Done.");
        let (h, rest) = header("Note: hi\nx");
        assert!(h.is_empty());
        assert_eq!(rest, "Note: hi\nx");
    }
}
