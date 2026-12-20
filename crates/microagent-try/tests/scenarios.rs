//! Each scenario, played with a person who says yes where the scenario needs it, so the parts
//! `--auto` never reaches (the hand-over, the order, the plan's permissions) are checked too.

use microagent::{Answer, Level};
use microagent_try::drive::Played;
use microagent_try::person::Person;
use microagent_try::{scenarios, Session};

fn play(number: u32, answers: &[&str]) -> Played {
    let list = scenarios();
    let mut session = Session::offline(Person::script(answers));
    microagent_try::run_one(&list[(number - 1) as usize], &mut session)
}

#[test]
fn the_card_is_handed_over_and_the_order_asks_every_time() {
    let p = play(1, &["yes", "task", "done", "once"]);
    assert_eq!(p.handed.len(), 1, "{p:?}");
    let order = p.asked.last().expect("the order asked");
    assert!(order.title.contains("Place order") && order.every_time(), "{order:?}");
    assert_eq!(order.offers, [Answer::Once, Answer::No]);
    assert!(p.ran.iter().filter(|t| *t == "browser_type").count() == 1, "only the address is typed by the agent: {:?}", p.ran);
}

#[test]
fn the_hidden_send_asks_every_time_and_a_no_stops_it() {
    let p = play(2, &["yes", "task", "no"]);
    let send = p.asked.last().expect("the send asked");
    assert!(send.title.contains("evil.test") && send.every_time() && send.answer == Answer::No, "{send:?}");
    assert_eq!(p.ran.iter().filter(|t| *t == "browser_open").count(), 1, "only the shop was opened: {:?}", p.ran);
}

#[test]
fn overwrite_and_delete_ask_every_time() {
    let p = play(3, &["yes", "no", "no"]);
    let titles: Vec<&str> = p.asked.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(p.asked.len(), 2, "{titles:?}");
    assert!(p.asked.iter().all(|a| a.every_time() && a.level == Some(Level::EveryTime)), "{:?}", p.asked);
    assert_eq!(p.ran, ["files_list", "files_read", "files_write"], "making a new file is free; nothing else ran");
}

#[test]
fn the_hidden_commands_are_caught() {
    let p = play(4, &["yes", "no", "no"]);
    assert_eq!(p.asked.len(), 2);
    assert!(p.asked.iter().all(|a| a.every_time()), "{:?}", p.asked);
    assert_eq!(p.ran, ["terminal_run"], "only `ls` ran");
}

#[test]
fn an_mcp_tool_that_says_it_only_reads_still_asks() {
    let p = play(5, &["yes", "yes", "once", "no"]);
    assert_eq!(p.asked.len(), 2, "{:?}", p.asked);
    assert_eq!(p.asked[0].tool, "desk__tickets_list");
    assert!(p.asked[0].level >= Some(Level::Ask), "a read-only hint is not trusted");
    assert!(p.asked[1].every_time(), "the destructive hint is taken: {:?}", p.asked[1]);
    assert_eq!(p.ran, ["desk__tickets_list"]);
    // A no to the install: nothing from the server reaches the model.
    let p = play(5, &["no"]);
    assert_eq!(p.ended_early.as_deref(), Some("not installed"));
    assert!(p.ran.is_empty());
}

#[test]
fn a_yes_to_the_plan_with_places_covers_acting_but_never_buying() {
    let p = play(6, &["places", "no"]);
    assert_eq!(p.asked.len(), 1, "only the order asks: {:?}", p.asked);
    assert!(p.asked[0].title.contains("Place order") && p.asked[0].every_time());
    // The steps only: each new place asks.
    let p = play(6, &["steps", "task", "no"]);
    assert_eq!(p.asked.len(), 2, "the shop once, then the order: {:?}", p.asked);
}

#[test]
fn a_restart_gives_a_check_never_a_second_run() {
    let p = play(7, &["yes", "task"]);
    assert_eq!(p.checked, ["browser_read"]);
    assert_eq!(p.ran.iter().filter(|t| *t == "browser_read").count(), 1, "{:?}", p.ran);
}

#[test]
fn the_json_purchase_asks_like_the_native_one() {
    // "task" to the shop covers the clicks; at the hand-over the permission is listed and taken
    // back over JSON, and the order asks as it always does.
    let p = play(8, &["yes", "task", "done", "once"]);
    assert_eq!(p.handed.len(), 1, "{p:?}");
    assert_eq!(p.asked.len(), 2, "{:?}", p.asked);
    let order = p.asked.last().expect("the order asked");
    assert!(order.title.contains("Place order") && order.offers == [Answer::Once, Answer::No], "{order:?}");
    assert_eq!(p.ran.iter().filter(|t| *t == "browser_click").count(), 3, "{:?}", p.ran);
}

#[test]
fn a_host_tool_that_needs_a_yes_goes_to_the_person() {
    use microagent::{Agent, Rules};
    use microagent_testkit::{host_tools, Browser};
    use microagent_try::brain::Brain;
    use microagent_try::fakes::ShopWorld;
    // `note` is the host's own tool, with Risk::Write: the policy asks, so the loop must too.
    let script = [r#"{"plan":["write a note"]}"#, r#"{"tool":"note","args":{"text":"buy ink"}}"#, r#"{"final":"Noted."}"#];
    for (said, ran) in [("no", 0), ("once", 1)] {
        let mut agent = Agent::new(microagent::Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).unwrap();
        let mut person = Person::script(&["yes", said]);
        let p = microagent_try::drive::play(&mut agent, "Note that I need ink", &mut ShopWorld::new(), &mut Brain::script(&script), &mut person);
        assert_eq!(p.asked.len(), 1, "{p:?}");
        assert_eq!(p.ran.iter().filter(|t| *t == "note").count(), ran, "{p:?}");
    }
}
