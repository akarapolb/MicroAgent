//! 3. Files.
//!
//! The person picked one folder, `Notes`. Listing and reading are free. Making a new file is free
//! too (it loses nothing). Overwriting a file and deleting one ask every time: no permission
//! covers them. Before each change the driver reports the file's facts (does it exist, its size
//! and version), and the judge decides from those, not from what the model says.

use microagent::{Agent, Extension, Tool};
use microagent_files::{Files, Folder};

use crate::drive::{Played, World};
use crate::fakes::Disk;
use crate::setup::{world_as, Setup};

pub const SCRIPT: &[&str] = &[
    r#"{"plan":["read the notes","write a summary","tidy up"]}"#,
    r#"{"tool":"files_list","args":{"path":"Notes"}}"#,
    r#"{"tool":"files_read","args":{"path":"Notes/todo.txt"}}"#,
    r#"{"tool":"files_write","args":{"path":"Notes/summary.txt","text":"Two things to do: ink, the report."}}"#,
    r#"{"tool":"files_write","args":{"path":"Notes/todo.txt","text":"(empty)"}}"#,
    r#"{"tool":"files_delete","args":{"path":"Notes/old.txt"}}"#,
    r#"{"final":"Summary written; todo cleared; old notes deleted."}"#,
];

pub const TASK: &str = "Summarise my notes, then clear todo.txt and delete old.txt";

pub fn setup() -> Setup {
    Setup {
        task: TASK,
        script: SCRIPT,
        tools: Vec::<Tool>::new,
        // The folder the person picked, by the name the model uses and its real place on the computer.
        extensions: Box::new(|| vec![Box::new(Files::new(vec![Folder::new("Notes", "/home/you/Notes")])) as Box<dyn Extension>]),
        world: Box::new(Disk::new(&[("/home/you/Notes/todo.txt", "buy ink\nfinish the report"), ("/home/you/Notes/old.txt", "notes from last year")])),
        install: None,
        restart_at: None,
        result,
    }
}

pub fn result(world: &dyn World, _: &Played, _: &Agent) -> String {
    let disk = world_as::<Disk>(world);
    let names: Vec<&str> = disk.files.keys().map(|k| k.trim_start_matches("/home/you/")).collect();
    format!("files now: {}; todo.txt: {:?}", names.join(", "), disk.files.get("/home/you/Notes/todo.txt").map(|(t, _)| t.as_str()).unwrap_or("(gone)"))
}
