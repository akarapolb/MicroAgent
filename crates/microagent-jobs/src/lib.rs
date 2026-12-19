//! # MicroAgent's jobs
//!
//! Tasks that wait for days, repeat, or start when something happens. Like MicroAgent, it does no
//! I/O and reads no clock: the host passes the time in, notices events, stores what this crate
//! gives it, and runs the task. This crate decides whether a job is due and allowed, and what a
//! task that nobody is watching may do. It compiles for WebAssembly.
//!
//! - [`Waits`] gives the model a `wait` tool; [`Waiting`] is a task put away until a time or an
//!   event, always with an end date.
//! - [`Job`] is the form of a job: when it starts, what it does, what it may do without asking,
//!   and its limits. Anything this version does not know is refused.
//! - [`Book`] is the check: is a job due, is it allowed, is it already running? It also stops
//!   loops (a job's own writes, as the host reports them, never start a job), keeps the daily limit, and skips or runs once
//!   after a missed time.
//! - [`nobody_there`] says which steps need the person; [`Held`] is a run that waits for them.
//! - [`Event`]s (a file arrived, a mail came) are written by others: [`Job::input`] puts their text
//!   in the context marked as outside and private, never in the task. [`Event::arrived`] turns a
//!   folder watcher's path into the event, only inside the folders the person picked.

mod book;
mod clock;
mod event;
mod job;
mod nobody;
mod wait;

pub use book::{same_path, Book, Check, Running, State, Why, KEEP_WRITES, MAX_WRITES};
pub use clock::{local_day, when_text, DAY, HOUR, MINUTE};
pub use event::{glob, Event, Watch};
pub use job::{permission, Job, Late, Limits, Start, MAX_CALLS, MAX_JOB_DAYS, MAX_PER_DAY};
pub use nobody::{nobody_there, Held};
pub use wait::{Until, Wait, Waiting, Waits, Woke, DEFAULT_WAIT_DAYS, MAX_WAIT_DAYS, NAME as WAIT_NAME, WAIT};
