//! # MicroAgent's evals
//!
//! Know whether a change makes the agent better or worse (build plan, Part 8).
//!
//! - **Record** a run with secrets left out: [`Recorder`] stands between the agent and any host
//!   and writes a [`Recording`] (8.1).
//! - **Replay** it without a model: [`replay`] answers the agent from the recording, and a changed
//!   rule shows up as [`Replayed::differences`] (8.2).
//! - **Rehearse** with a real model and fake drivers: [`Rehearsal`] runs on the fake [`World`], and
//!   its wall stops anything that would send, buy, post, sign or delete (8.3).
//! - **Score** a run: finished or not, asks, calls, tokens and cost, read from the recording alone
//!   ([`Score`], 8.4).
//! - **Starting numbers** from the owner's ten tasks ([`tasks::all`]), each run three times within
//!   the cost limits, as a [`Table`] (8.5). The runner for a real model is the native binary
//!   `evals`; nothing here does any I/O, so the library compiles for WebAssembly.
//! - **Side by side**: [`run_side_by_side`] carries out every ready step at once, as a host with
//!   agents side by side does, and counts the [`Rounds`], to compare several agents with one (13.6).
//! - **Practice** (Part 16): [`Practice`] tries two changed versions of an improvement on one task
//!   in rehearsal, beside the setup in use, and keeping that setup is always a possible answer.

mod record;
mod redact;
mod rehearse;
mod replay;
mod practice;
mod score;
mod side;
mod suite;
pub mod tasks;
pub mod world;

pub use record::{judged_json, level_name, marks_from, marks_json, output_from, output_json, reply_from, reply_json, stop_name, Recorder, Recording, RECORDING};
pub use redact::{Redactor, LEFT_OUT};
pub use rehearse::{estimated, Model, Person, Rehearsal, Scripted, NEVER};
pub use replay::{diff, replay, Player, Replayed};
pub use practice::{Choice, Older, Practice, Practiced, Proposal, Saved, Tried, CURRENT, SIDE_A, SIDE_B};
pub use score::{check, cost, round2, Budget, Check, Score, Table};
pub use side::{replay_side_by_side, run_side_by_side, run_suppliers, suppliers_agent, suppliers_checks, suppliers_world, Rounds, SideRun, SUPPLIERS};
pub use suite::{rescore, run_suite, run_task, run_task_with, worst_request, Ran, Rescored};
pub use world::World;
