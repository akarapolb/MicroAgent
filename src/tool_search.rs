//! Finding tools when needed (build part 10.5).
//!
//! With many tools, describing every one in each request costs more than the task. Past a number
//! the host sets ([`crate::Agent::with_tool_search`]), the model is shown the full description of
//! only a few (the ones the host pins, the kernel's own, and those it found), the others by name
//! alone, and a `find_tool` tool. Finding gives the full descriptions of the best matches, and from
//! then on they are in the model's list and can be called. A tool not yet found cannot be called. A
//! found tool goes through the same gate as any other.

use crate::tool::Tool;

/// The name of the tool that finds tools. Reserved. The agent answers it itself.
pub const FIND_TOOL: &str = "find_tool";

/// The most tools one search gives.
pub const MAX_FOUND: usize = 5;

/// The tool the model uses to find the others.
pub(crate) fn find_tool() -> Tool {
    Tool::new(FIND_TOOL, "Find tools for a job among the other tools, which are listed by name only: gives the full description of the best matches, and they can be called from then on.")
        .arg("query", crate::tool::Kind::Text, "What the tool should do, in a few words, or its name")
}

/// The words of a text, in lower case, for matching.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2).map(str::to_lowercase).collect()
}

/// The tools that best fit `query`, best first, at most [`MAX_FOUND`]: a word of the query in a
/// tool's name counts three, in its description or its arguments' one. The exact name wins. Ties keep
/// the tools' order.
pub(crate) fn best<'a>(tools: &[&'a Tool], query: &str) -> Vec<&'a Tool> {
    let q = query.trim().to_lowercase();
    if let Some(t) = tools.iter().find(|t| t.name.to_lowercase() == q) {
        return vec![t];
    }
    let wanted = words(&q);
    let mut scored: Vec<(usize, usize, &Tool)> = tools
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let name = words(&t.name);
            let mut text = t.help.clone();
            for a in &t.args {
                text.push(' ');
                text.push_str(&a.name);
                text.push(' ');
                text.push_str(&a.help);
            }
            let help = words(&text);
            let score = wanted.iter().map(|w| 3 * name.iter().filter(|n| n.starts_with(w.as_str())).count().min(1) + help.iter().filter(|h| h.starts_with(w.as_str())).count().min(1)).sum();
            (score, i, *t)
        })
        .filter(|(s, _, _)| *s > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(MAX_FOUND).map(|(_, _, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_matches_come_first() {
        let tools = [Tool::new("weather_now", "The weather in a city now"), Tool::new("invoice_find", "Find an invoice by number"), Tool::new("calendar_add", "Add an event to the calendar, such as a meeting")];
        let refs: Vec<&Tool> = tools.iter().collect();
        assert_eq!(best(&refs, "Invoice")[0].name, "invoice_find");
        assert_eq!(best(&refs, "invoice_find").len(), 1);
        assert_eq!(best(&refs, "add a meeting")[0].name, "calendar_add");
        assert!(best(&refs, "zzz").is_empty());
    }
}
