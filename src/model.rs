//! The model layer's own types: real messages next to the old text prompt.
//!
//! A host that sets [`crate::Config::messages`] gets [`crate::ModelRequest::messages`] as well as
//! `system` and `prompt`. The messages follow the caching rules: what changes least comes first,
//! the conversation only grows at the end, and old text is cut rarely, in large pieces.

use crate::agent::Attachment;

/// Who a message is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// The instructions and the tools.
    System,
    /// The person, the app, and results in the text form.
    User,
    /// The model.
    Assistant,
    /// A tool's result in the native form; its message has `call_id`.
    Tool,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

/// One piece of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Block {
    Text(String),
    /// A picture or another file: a task's attachment, or a picture a tool gave back.
    File(Attachment),
}

/// One message to the model.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Message {
    pub role: Role,
    pub content: Vec<Block>,
}

impl Message {
    pub fn new(role: Role, text: impl Into<String>) -> Message {
        Message { role, content: vec![Block::Text(text.into())] }
    }

    /// All its text, in order, without the files.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for b in &self.content {
            if let Block::Text(t) = b {
                s.push_str(t);
            }
        }
        s
    }
}
