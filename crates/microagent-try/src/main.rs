//! `cargo run -p microagent-try -- --help`

use microagent_try::person::Person;
use microagent_try::{run_one, scenarios, Session};

const HELP: &str = "Try MicroAgent: short scenarios that show each step the host sees.

Usage: microagent-try [SCENARIO...] [OPTIONS]

  SCENARIO           numbers from the menu (1-8), or `all`. Without one: a menu.

Options:
  --auto             run without a person: yes to each plan's steps only (no permissions),
                     no to every ask, \"not done\" to every hand-over. Never approves anything.
                     Runs every scenario unless some are named.
  -h, --help         this text
";

struct Options {
    picked: Vec<u32>,
    auto: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut picked = Vec::new();
    let mut auto = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--auto" => auto = true,
            "all" => picked.extend(1..=8),
            n => match n.parse::<u32>() {
                Ok(k) if (1..=8).contains(&k) => picked.push(k),
                _ => return Err(format!("unknown argument {n:?}; see --help")),
            },
        }
        i += 1;
    }
    if auto && picked.is_empty() {
        picked.extend(1..=8);
    }
    Ok(Options { picked, auto })
}

fn menu(session: &mut Session) {
    let list = scenarios();
    loop {
        println!();
        println!("Try MicroAgent. Every ask is yours: answer with the letters shown.");
        for s in &list {
            println!("  {}. {:<34} {}", s.number, s.name, s.shows);
        }
        print!("Pick a number, `all`, or `q`: ");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        match line.trim() {
            "q" | "quit" | "" => return,
            "all" => list.iter().for_each(|s| {
                run_one(s, session);
            }),
            n => match list.iter().find(|s| s.number.to_string() == n) {
                Some(s) => {
                    run_one(s, session);
                }
                None => println!("No scenario {n:?}."),
            },
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return;
    }
    let options = match parse(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("microagent-try: {e}");
            std::process::exit(2);
        }
    };
    let mut session = Session::offline(if options.auto { Person::Auto } else { Person::Keyboard });
    if options.picked.is_empty() {
        menu(&mut session);
        return;
    }
    let list = scenarios();
    for n in options.picked {
        run_one(&list[(n - 1) as usize], &mut session);
    }
}
