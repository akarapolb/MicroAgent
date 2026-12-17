//! The same item is put in the cart at most twice in a task (Center site trial: one rice cooker,
//! nine times).

mod fake;

use fake::{agent, call, el, go, page, Does, FakeBrowser, Model, PLAN};
use microagent::{Answer, Step};
use serde_json::json;

fn central() -> FakeBrowser {
    FakeBrowser::new().with(
        "https://www.central.test/th/rice-cooker",
        page(
            "Rice cooker 1.8 l, 1,290 THB.",
            vec![
                el("e1", json!({"role": "button", "label": "เพิ่มลงตะกร้า", "item": "Rice cooker 1.8 l"}), Does::Cart("rice cooker".into())),
                el("e2", json!({"role": "button", "label": "Add to cart", "item": "Kettle"}), Does::Cart("kettle".into())),
            ],
        ),
    )
}

#[test]
fn the_third_add_of_one_item_is_refused() {
    let add = |e: &str| call("browser_click", json!({"element": e}));
    let script = [PLAN.to_owned(), call("browser_open", json!({"url": "https://www.central.test/th/rice-cooker"})), add("e1"), add("e1"), add("e1"), add("e2"), r#"{"final":"ok"}"#.to_owned()];
    let mut model = Model::new(&script);
    let mut b = central();
    let mut a = agent();
    let mut step = a.start("Put a rice cooker in the cart at https://www.central.test/th/rice-cooker", "");
    let mut asks = 0;
    let mut prompts = Vec::new();
    loop {
        step = match step {
            Step::Approve(q) => {
                asks += 1;
                a.decide(q.id, Answer::Task).unwrap()
            }
            Step::Ask(r) => {
                prompts.push(r.prompt.clone());
                a.reply(&model.next())
            }
            Step::Plan(_) => a.approve_plan(true),
            Step::Inspect(s) => a.facts(s.id, b.facts(&s.tool, &s.args)).unwrap(),
            Step::Run(c) => {
                let out = b.run(&c);
                a.result(c.id, out)
            }
            Step::Done(_) => break,
            other => panic!("{other:?}"),
        };
    }
    assert_eq!(b.cart, vec!["rice cooker", "rice cooker", "kettle"], "twice, then refused; another item is fine");
    assert_eq!(asks, 1, "one yes for the site, for the task, covers the cart acts too");
    let refused = prompts.iter().any(|p| p.contains("already put \"Rice cooker 1.8 l\" in the cart 2 times"));
    assert!(refused, "the model is told why: {}", prompts.last().unwrap());
    assert!(a.snapshot().contains("Rice cooker 1.8 l"), "the count is saved with the task");
}

#[test]
fn the_limit_can_be_set() {
    use microagent::{Agent, Config, Rules};
    use microagent_browser::Browser;
    let mut a = Agent::new(Config::default(), vec![]).with_extensions(vec![Box::new(Browser::new().cart_limit(1))], Rules::default(), vec![]).unwrap();
    let add = call("browser_click", json!({"element": "e1"}));
    let mut model = Model::new(&[PLAN.to_owned(), call("browser_open", json!({"url": "https://www.central.test/th/rice-cooker"})), add.clone(), add]);
    let mut b = central();
    let mut step = a.start("https://www.central.test/th/rice-cooker", "");
    loop {
        step = match go(&mut a, step, &mut b, &mut model) {
            Step::Approve(q) => a.decide(q.id, Answer::Task).unwrap(),
            _ => break,
        };
    }
    assert_eq!(b.cart.len(), 1);
}
