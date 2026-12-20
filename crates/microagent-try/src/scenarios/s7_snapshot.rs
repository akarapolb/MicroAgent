//! 7. Stop, save and open again.
//!
//! A host should save the agent (`Agent::snapshot`, plain JSON text) before it carries out a call.
//! Here the host is handed a call, saves, carries it out, and then "the power goes" before it can
//! report the result. On restart it opens the snapshot with `Agent::open`. The call that was in
//! the host's hands does not come back as a second `Step::Run`: it comes back as `Step::Check`,
//! "this may have happened, find out". The host answers with the result if it knows it, or
//! `settle(Unknown)` if it does not, and the model is told so. Nothing runs twice by itself.
//!
//! The same holds for "Place order": `tests/saving.rs` in the kernel shows it.

use microagent::{Agent, Reopen, Rules, Step};
use microagent_testkit::{host_tools, Browser};

use crate::drive::{drive, line, Played, World};
use crate::fakes::ShopWorld;
use crate::Session;

pub const SCRIPT: &[&str] = &[
    r#"{"plan":["open the shop","read the page","put ink in the cart"]}"#,
    r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#,
    r#"{"tool":"browser_read","args":{}}"#,
    r#"{"tool":"browser_click","args":{"ref":"e2"}}"#,
    r#"{"final":"The ink is in the cart."}"#,
];

pub const TASK: &str = "Put black ink in the cart at https://shop.test/ink";

pub fn run(session: &mut Session) -> Played {
    let config = session.config();
    let mut agent = Agent::new(config.clone(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).expect("the names are free");
    let mut world = ShopWorld::new();
    let (mut brain, person) = session.parts(SCRIPT);
    let mut played = Played::default();

    line("task", TASK);
    let first = agent.start(TASK, "");
    // Drive until the host is handed the page read, then stop there.
    let step = drive(&mut agent, first, &mut world, &mut brain, person, &mut played, &|s| matches!(s, Step::Run(c) if c.name == "browser_read"));
    let Step::Run(call) = step else {
        line("note", "the model never asked to read the page, so there was nothing to stop in");
        return played;
    };

    // The host saves first, then carries the call out...
    let snapshot = agent.snapshot();
    line("save", &format!("snapshot taken at revision {} ({} bytes of JSON), with {} in the host's hands", agent.revision(), snapshot.len(), call.name));
    let out = world.run(&call);
    line("run", &format!("{} -> {}", call.name, crate::drive::cut(&out.text, 60)));
    played.ran.push(call.name.clone());
    // ...and the power goes before it can say what happened.
    drop(agent);
    line("crash", "the program stops before it reports the result");

    // On restart: open the snapshot with the same extensions. `sealed` says the host checked that
    // the saved text is its own, unchanged (here it never left memory); an unsealed one loses its
    // permissions.
    let mut agent = Agent::open(config, host_tools(), &snapshot, Reopen::new(vec![Box::new(Browser::new())]).sealed(true)).expect("the snapshot opens");
    line("open", "Agent::open, then resume()");
    let step = agent.resume();
    drive(&mut agent, step, &mut world, &mut brain, person, &mut played, &|_| false);

    let twice: Vec<u32> = world.runs.iter().filter(|(_, n)| **n > 1).map(|(id, _)| *id).collect();
    line("result", &format!("Step::Check seen: {}; host calls carried out twice: {}", played.checked.len(), if twice.is_empty() { "none".into() } else { format!("{twice:?} (a bug)") }));
    played
}
