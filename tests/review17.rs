//! One test for each kernel finding of the independent safety review in build part 17.3
//! (`part17-safety-review.md`), named after the finding.

mod common;

use common::shop::{host_tools, Browser, Model, Shop};
use microagent::{Agent, Config, Extension, Input, Kind, Level, Policy, Risk, Rules, Step, Tool};

const PLAN: &str = r#"{"plan":["do it"]}"#;

fn browser() -> Vec<Box<dyn Extension>> {
    vec![Box::new(Browser::new())]
}

/// Runs the script until the first Run of one of the host's own tools.
fn to_host_run(a: &mut Agent, first: Step, shop: &mut Shop, model: &mut Model) -> microagent::ToolCall {
    let mut step = first;
    for _ in 0..50 {
        step = match step {
            Step::Ask(_) => a.reply(&model.next()),
            Step::Plan(_) => a.approve_plan(true),
            Step::Run(c) if !c.from_extension() => return c,
            Step::Run(c) => {
                let out = shop.run(&c);
                a.result(c.id, out)
            }
            Step::Inspect(s) => a.facts(s.id, shop.inspect(&s.args)).unwrap(),
            other => panic!("{other:?}"),
        };
    }
    panic!("no host call")
}

/// K1: with extensions, a host tool that reaches outside or spends money asks every time, even
/// under a policy that would let it run.
#[test]
fn k1_a_host_tool_that_sends_or_pays_gets_the_fixed_floor() {
    let mut tools = host_tools();
    tools.push(Tool::new("send_mail", "Sends a mail").arg("to", Kind::Text, "To").risk(Risk::Outside));
    tools.push(Tool::new("pay", "Pays a bill").arg("amount", Kind::Number, "How much").risk(Risk::Money));
    let lax = Policy { outside: false, ..Policy::TRUSTING };
    for reply in [r#"{"tool":"send_mail","args":{"to":"me@home.test"}}"#, r#"{"tool":"pay","args":{"amount":5}}"#] {
        let mut a = Agent::new(Config { policy: lax, ..Config::default() }, tools.clone()).with_extensions(browser(), Rules::default(), vec![]).unwrap();
        let first = a.begin(Input::new("Do it"));
        let call = to_host_run(&mut a, first, &mut Shop::new(), &mut Model::new(&[PLAN, reply]));
        assert!(call.ask, "{reply}");
        assert_eq!(call.judged.expect("judged").verdict.level, Level::EveryTime, "{reply}");
    }
    // A search that only sends its words, with nothing private read, still runs.
    let mut a = Agent::new(Config::default(), tools).with_extensions(browser(), Rules::default(), vec![]).unwrap();
    let first = a.begin(Input::new("Find ink"));
    let call = to_host_run(&mut a, first, &mut Shop::new(), &mut Model::new(&[PLAN, r#"{"tool":"search","args":{"q":"black ink"}}"#]));
    assert!(!call.ask && call.judged.is_none());
}
