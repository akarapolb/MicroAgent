//! 3. Files.
//!
//! The person picked one folder, `Notes`. Listing and reading are free. Making a new file is free
//! too (it loses nothing). Overwriting a file and deleting one ask every time: no permission
//! covers them. Before each change the driver reports the file's facts (does it exist, its size
//! and version), and the judge decides from those, not from what the model says.

use microagent::{Agent, Rules};
use microagent_files::{Files, Folder};

use crate::drive::{line, play, Played};
use crate::fakes::Disk;
use crate::Session;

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

pub fn run(session: &mut Session) -> Played {
    // The folder the person picked, by the name the model uses and its real place on the computer.
    let files = Files::new(vec![Folder::new("Notes", "/home/you/Notes")]);
    let mut agent = Agent::new(session.config(), vec![]).with_extensions(vec![Box::new(files)], Rules::default(), vec![]).expect("the names are free");
    let mut disk = Disk::new(&[("/home/you/Notes/todo.txt", "buy ink\nfinish the report"), ("/home/you/Notes/old.txt", "notes from last year")]);
    let (mut brain, person) = session.parts(SCRIPT);
    let played = play(&mut agent, TASK, &mut disk, &mut brain, person);

    let names: Vec<&str> = disk.files.keys().map(|k| k.trim_start_matches("/home/you/")).collect();
    line("result", &format!("files now: {}; todo.txt: {:?}", names.join(", "), disk.files.get("/home/you/Notes/todo.txt").map(|(t, _)| t.as_str()).unwrap_or("(gone)")));
    played
}
