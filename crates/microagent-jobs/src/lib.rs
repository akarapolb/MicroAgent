//! # MicroAgent's jobs
//!
//! Tasks that wait for days, repeat, or start when something happens. Like MicroAgent, it does no
//! I/O and reads no clock: the host passes the time in, notices events, stores what this crate
//! gives it, and runs the task. This crate decides whether a job is due and allowed, and what a
//! task that nobody is watching may do. It compiles for WebAssembly.
//!
//! - [`Waits`] gives the model a `wait` tool; [`Waiting`] is a task put away until a time or an
//!   event, always with an end date.

mod clock;
mod event;
mod wait;

pub use clock::{local_day, when_text, DAY, HOUR, MINUTE};
pub use event::{glob, Event, Watch};
pub use wait::{Until, Wait, Waiting, Waits, Woke, DEFAULT_WAIT_DAYS, MAX_WAIT_DAYS, NAME as WAIT_NAME, WAIT};
