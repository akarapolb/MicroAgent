//! The model. Here it is a script: each scenario says what the model replies, in order, so every
//! run is the same and costs nothing.

use std::collections::VecDeque;

use microagent::Reply;

/// Who plays the model in a scenario.
pub enum Brain {
    Script(VecDeque<String>),
}

impl Brain {
    pub fn script(replies: &[&str]) -> Brain {
        Brain::Script(replies.iter().map(|s| s.to_string()).collect())
    }

    /// The model's reply to one request.
    pub fn answer(&mut self, _system: &str, _prompt: &str, _max_tokens: u32) -> Result<Reply, String> {
        match self {
            Brain::Script(list) => Ok(Reply::text(&list.pop_front().unwrap_or_else(|| r#"{"final":"The script ran out."}"#.into()))),
        }
    }
}
