//! Fixes from the part 17 safety review for files.

mod fake;

use fake::folders;
use microagent::Level;
use microagent_files::{judge_once, Files};
use serde_json::json;

#[test]
fn t12_writing_a_file_a_program_runs_later_asks_every_time() {
    let write = |path: &str, real: &str| judge_once(&Files::new(folders()), "files_write", json!({"path": path, "text": "x"}), json!({"exists": false, "real": real})).unwrap().verdict.level;
    assert_eq!(write("Site/.git/hooks/post-checkout", "/home/dana/Site/.git/hooks/post-checkout"), Level::EveryTime);
    assert_eq!(write("Site/.envrc", "/home/dana/Site/.envrc"), Level::EveryTime);
    assert_eq!(write("Docs/new.txt", "/home/dana/Docs/new.txt"), Level::Free);
}
