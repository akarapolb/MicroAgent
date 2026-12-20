//! The person at the keyboard. Every approval in the playground comes from here, and only from
//! here: a real prompt on stdin, `--auto` (which says no to every ask), or, in the crate's own
//! tests, a fixed list of answers.

use std::collections::VecDeque;
use std::io::{BufRead, Write};

use microagent::{Answer, Ended};

/// What the person is shown for one ask: the same whether it came from a `Step::Approve` or from
/// an `"approve"` message on the JSON wire.
#[derive(Clone, Debug, Default)]
pub struct Card {
    pub title: String,
    pub place: String,
    pub why: String,
    pub effects: Vec<String>,
    pub facts: Vec<(String, String)>,
    /// The answers the gate allows here. Nothing else may be given.
    pub offers: Vec<Answer>,
}

/// Who answers.
pub enum Person {
    /// A real person, on stdin. End of input counts as "no".
    Keyboard,
    /// `--auto`: yes to a plan's steps (which allows nothing that asks, and gives no permission),
    /// no to every ask, and "not done" for every hand-over. It never approves anything.
    Auto,
    /// For tests: the answers in order (`once`, `task`, `always`, `no`; `yes`, `places`, `no` for
    /// a plan; `done`, `not_done` for a hand-over; `yes`, `no` for an install). When they run out,
    /// every answer is the careful one.
    Script(VecDeque<String>),
}

impl Person {
    pub fn script(answers: &[&str]) -> Person {
        Person::Script(answers.iter().map(|s| s.to_string()).collect())
    }

    /// Reads one answer: the keyboard's line, or the script's next word. `None` at the end.
    fn read(&mut self, prompt: &str) -> Option<String> {
        match self {
            Person::Keyboard => {
                print!("{prompt}");
                let _ = std::io::stdout().flush();
                let mut line = String::new();
                match std::io::stdin().lock().read_line(&mut line) {
                    Ok(0) | Err(_) => None,
                    Ok(_) => Some(line.trim().to_lowercase()),
                }
            }
            Person::Auto => None,
            Person::Script(list) => {
                let a = list.pop_front();
                println!("{prompt}{}", a.as_deref().unwrap_or("(no answer: the careful one)"));
                a
            }
        }
    }

    /// Whether `--auto` is answering, for the lines that say so.
    pub fn auto(&self) -> bool {
        matches!(self, Person::Auto)
    }

    /// A plan: `(yes, with its permissions)`. Permissions are offered only when the plan has some.
    pub fn plan(&mut self, has_permissions: bool) -> (bool, bool) {
        if self.auto() {
            println!("            auto: yes to the steps only, no permissions (every ask below is still answered no)");
            return (true, false);
        }
        let prompt = if has_permissions { "            approve? [y] yes, with these permissions for the task / [s] the steps only / [n] no: " } else { "            approve? [y]es / [n]o: " };
        loop {
            match self.read(prompt).as_deref() {
                None | Some("n" | "no") => return (false, false),
                Some("y" | "yes" | "places") if has_permissions => return (true, true),
                Some("y" | "yes" | "s" | "steps" | "places") => return (true, false),
                Some(_) => println!("            please answer with one of the letters shown"),
            }
        }
    }

    /// An ask: one of `card.offers`, never anything else.
    pub fn decide(&mut self, card: &Card) -> Answer {
        if self.auto() {
            println!("            auto: no");
            return Answer::No;
        }
        let choices: Vec<String> = card.offers.iter().map(|a| format!("[{}]{}", &a.name()[..1], &a.name()[1..])).collect();
        let prompt = format!("            answer {}: ", choices.join(" / "));
        loop {
            let Some(said) = self.read(&prompt) else { return Answer::No };
            let one_letter = said.chars().count() == 1;
            let picked = card.offers.iter().copied().find(|a| a.name() == said || (one_letter && a.name().starts_with(said.as_str())));
            match picked {
                Some(a) => return a,
                None => println!("            not offered here; the gate allows only: {}", card.offers.iter().map(|a| a.name()).collect::<Vec<_>>().join(", ")),
            }
        }
    }

    /// A hand-over: the person does this part themselves. The playground never asks for, reads
    /// or keeps what they would type.
    pub fn hand_over(&mut self) -> Ended {
        if self.auto() {
            println!("            auto: not done");
            return Ended::NotDone;
        }
        loop {
            match self.read("            (in a real app you would type it in the page yourself; nothing is typed here) [d]one / [n]ot done: ").as_deref() {
                Some("d" | "done") => return Ended::Done,
                None | Some("n" | "not_done" | "not done") => return Ended::NotDone,
                Some(_) => println!("            please answer d or n"),
            }
        }
    }

    /// A yes or no outside the agent, such as installing a plugin.
    pub fn agree(&mut self, prompt: &str) -> bool {
        if self.auto() {
            println!("{prompt}auto: no");
            return false;
        }
        loop {
            match self.read(prompt).as_deref() {
                Some("y" | "yes") => return true,
                None | Some("n" | "no") => return false,
                Some(_) => println!("            please answer y or n"),
            }
        }
    }
}
