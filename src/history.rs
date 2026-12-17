//! What is kept, cut or summarised of the conversation the messages show: a part the host can swap.
//!
//! The beginning of the messages is what a provider caches, so [`Chunks`], the default, cuts
//! rarely and in large pieces: nothing until the history outgrows its room, then down to a part
//! of it in one go. [`Window`] is the old way, cutting a little at every step.

/// Decides where the history in the messages starts. One per agent, set by the host with
/// [`crate::Agent::with_history`]; a plugin cannot change it.
pub trait History: Send + Sync {
    fn name(&self) -> &str;

    /// Where the history should start now. `sizes` has each turn's size in tokens (estimated),
    /// `from` is where it starts now and `room` how many tokens it may use. Return `from` to keep
    /// the beginning as it is; anything larger cuts the turns before it. The agent moves a start
    /// that falls on a result forward, past it, so a result is never shown without its call.
    fn start(&self, sizes: &[usize], from: usize, room: usize) -> usize;

    /// After the provider refused a request as too long: where to start so the history fits in
    /// `room`, which is smaller than before. By default, the newest turns that fit.
    fn shrink(&self, sizes: &[usize], from: usize, room: usize) -> usize {
        newest_that_fit(sizes, from, room)
    }
}

/// The first turn of the newest ones that fit in `room`, never before `from`. At least the last
/// turn is kept.
pub fn newest_that_fit(sizes: &[usize], from: usize, room: usize) -> usize {
    let mut used = 0;
    let mut start = sizes.len();
    for i in (from..sizes.len()).rev() {
        if used + sizes[i] > room && start < sizes.len() {
            break;
        }
        used += sizes[i];
        start = i;
    }
    start.min(sizes.len())
}

/// The default: no cut while the history fits; once it outgrows its room, one cut down to `keep`
/// of the room (a half by default). So the beginning changes seldom, and a cached beginning is
/// reused for many turns.
#[derive(Clone, Copy, Debug)]
pub struct Chunks {
    /// The part of the room left after a cut, between 0.1 and 0.9.
    pub keep: f32,
}

impl Default for Chunks {
    fn default() -> Self {
        Chunks { keep: 0.5 }
    }
}

impl History for Chunks {
    fn name(&self) -> &str {
        "chunks"
    }

    fn start(&self, sizes: &[usize], from: usize, room: usize) -> usize {
        let used: usize = sizes.iter().skip(from).sum();
        if used <= room {
            return from;
        }
        let keep = self.keep.clamp(0.1, 0.9);
        newest_that_fit(sizes, from, (room as f32 * keep) as usize)
    }
}

/// The old way: the newest turns that fit, at every step. The beginning changes often, so a
/// provider's cache is rarely used.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window;

impl History for Window {
    fn name(&self) -> &str {
        "window"
    }

    fn start(&self, sizes: &[usize], from: usize, room: usize) -> usize {
        newest_that_fit(sizes, from, room)
    }
}

/// A rough count of tokens: a quarter of the ASCII characters and one for every other character,
/// so text in Thai, Chinese and the like is not undercounted. Good enough to decide cuts; the
/// provider's own count is what [`crate::Usage`] reports.
pub fn estimate_tokens(text: &str) -> usize {
    let (mut ascii, mut other) = (0usize, 0usize);
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    ascii.div_ceil(4) + other
}

/// What a provider's "too long" error says: the model's limit and what the request came to, when
/// it gives them (0 when it does not). `None` when the error is not about length.
///
/// "This model's maximum context length is 32768 tokens. However, you requested 41234 tokens"
/// (OpenAI, vLLM), "prompt is too long: 210000 tokens > 200000 maximum" (Anthropic), "the request
/// exceeds the available context size" (llama.cpp), `context_length_exceeded`.
pub fn too_long(error: &str) -> Option<(u64, u64)> {
    let m = error.to_lowercase();
    let nums = |s: &str| -> Vec<u64> { s.split(|c: char| !c.is_ascii_digit()).filter(|d| d.len() >= 3).filter_map(|d| d.parse().ok()).collect() };
    if let Some(at) = m.find("prompt is too long") {
        return Some(match nums(&m[at..]).as_slice() {
            [used, limit, ..] => (*limit, *used),
            [limit] => (*limit, 0),
            [] => (0, 0),
        });
    }
    let keys = [
        "maximum context length",
        "context_length_exceeded",
        "context length",
        "context window",
        "context size",
        "n_ctx",
        "exceeds the context",
        "too many tokens",
        "input is too long",
        "request too large",
    ];
    let at = keys.iter().find_map(|k| m.find(k))?;
    let limit = nums(&m[at..]).first().copied().unwrap_or(0);
    let used = ["requested", "resulted in", "contains at least", "prompt has", "prompt is", "request ("].iter().find_map(|k| m.find(k).and_then(|i| nums(&m[i..]).first().copied())).unwrap_or(0);
    Some((limit, used))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_about_length_are_known() {
        assert_eq!(too_long("This model's maximum context length is 32768 tokens. However, you requested 41234 tokens (40434 in the messages, 800 in the completion)."), Some((32768, 41234)));
        assert_eq!(too_long("prompt is too long: 210000 tokens > 200000 maximum"), Some((200000, 210000)));
        assert_eq!(too_long("request (40000 tokens) exceeds the available context size (32768 tokens), try increasing it"), Some((32768, 40000)));
        assert_eq!(too_long(r#"{"error":{"code":"context_length_exceeded"}}"#), Some((0, 0)));
        assert_eq!(too_long("Incorrect API key provided"), None);
        assert_eq!(too_long("rate limit reached"), None);
    }

    #[test]
    fn thai_is_not_undercounted() {
        assert_eq!(estimate_tokens("abcdefgh"), 2);
        assert_eq!(estimate_tokens("ภาษาไทย"), 7);
    }

    #[test]
    fn chunks_cut_rarely_and_large() {
        let sizes = vec![100; 10];
        assert_eq!(Chunks::default().start(&sizes, 0, 1000), 0, "it fits: no cut");
        assert_eq!(Chunks::default().start(&sizes, 0, 900), 6, "over: cut to half the room");
        assert_eq!(Window.start(&sizes, 0, 900), 1, "the old way cuts one");
    }
}
