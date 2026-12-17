//! Buys ink in a fake shop, with a fake browser and a scripted model, and prints every step the
//! host sees: what is judged, what the person is asked, and what is handed over to them.
//!
//! `cargo run --example shop`

#[path = "../tests/common/shop.rs"]
mod shop;

use microagent::{Agent, Answer, Config, Ended, Level, Rules, Step};
use shop::{host_tools, Browser, Model, Shop};

fn main() {
    let script = [
        r#"{"plan":["open the shop","put ink in the cart","pay"]}"#,
        r#"{"tool":"browser_open","args":{"url":"https://shop.test/ink"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e2"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e6"}}"#,
        r#"{"tool":"browser_type","args":{"ref":"e3","text":"12 Garden Road"}}"#,
        r#"{"tool":"browser_type","args":{"ref":"e4","text":"4111 1111 1111 1111"}}"#,
        r#"{"tool":"browser_click","args":{"ref":"e5"}}"#,
        r#"{"final":"Ordered one black ink."}"#,
    ];
    let mut model = Model::new(&script);
    let mut shop = Shop::new();
    let mut agent = Agent::new(Config::default(), host_tools()).with_extensions(vec![Box::new(Browser::new())], Rules::default(), vec![]).expect("names are free");

    let mut step = agent.start("Buy black ink at https://shop.test/ink", "");
    loop {
        step = match step {
            Step::Ask(_) => agent.reply(&model.next()),
            Step::Plan(plan) => {
                println!("plan: {}", plan.join(" / "));
                agent.approve_plan(true)
            }
            Step::Inspect(s) => {
                println!("look:     {} {}", s.tool, s.args);
                agent.facts(s.id, shop.inspect(&s.args)).expect("its step")
            }
            Step::Approve(a) => {
                let j = &a.judged.judgement;
                let facts: Vec<String> = j.facts.iter().map(|f| format!("{}: {}", f.name, f.value)).collect();
                // The person here says yes for the task when that is offered, else yes once.
                let answer = if a.offers.contains(&Answer::Task) { Answer::Task } else { Answer::Once };
                println!("ASK:      {} at {} ({}) [{}] -> {}", j.title, j.place, a.why, facts.join(", "), answer.name());
                agent.decide(a.id, answer).expect("an offered answer")
            }
            Step::HandOver(h) => {
                println!("HAND OVER: {} (the person types it themselves)", h.judged.judgement.title);
                agent.handed(h.id, Ended::Done).expect("its step")
            }
            Step::Run(call) => {
                let level = call.judged.as_ref().map(|j| j.verdict.level).unwrap_or(Level::Free);
                println!("run:      {} {} (judged {level:?})", call.name, call.args);
                let out = shop.run(&call);
                agent.result(call.id, out)
            }
            Step::Done(o) => {
                println!("done:     {} ({} calls)", o.summary, o.calls);
                break;
            }
            _ => agent.unsupported(),
        };
    }
    println!("ordered: {}, typed by the agent: {:?}", shop.ordered, shop.typed);
}
