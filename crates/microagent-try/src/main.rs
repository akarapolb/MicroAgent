//! `cargo run -p microagent-try -- --help`

use microagent_try::brain::Remote;
use microagent_try::person::Person;
use microagent_try::{run_one, scenarios, Session};

const HELP: &str = "Try MicroAgent: short scenarios that show each step the host sees.

Usage: microagent-try [SCENARIO...] [OPTIONS]

  SCENARIO           numbers from the menu (1-8), or `all`. Without one: a menu.

Options:
  --auto             run without a person: yes to each plan's steps only (no permissions),
                     no to every ask, \"not done\" to every hand-over. Never approves anything.
                     Runs every scenario unless some are named.
  --model URL        use a real OpenAI-compatible endpoint, such as https://api.openai.com/v1,
                     instead of the scripted model. The fake shop, folder and server stay.
  --model-name NAME  the model to ask for (required with --model)
  --cap MONEY        the most the whole run may spend (required with --model)
  --price IN,OUT     what a million input and output tokens cost, in the same money as --cap
                     (required with --model, so the cap can be kept)
  --key-env VAR      the environment variable that holds the key (default MICROAGENT_TRY_KEY).
                     The key is never printed, logged or stored.
  -h, --help         this text
";

struct Options {
    picked: Vec<u32>,
    auto: bool,
    remote: Option<Remote>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut picked = Vec::new();
    let (mut auto, mut url, mut name, mut cap, mut price, mut key_env) = (false, None, None, None, None, "MICROAGENT_TRY_KEY".to_owned());
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut value = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{a} needs a value"))
        };
        match a {
            "--auto" => auto = true,
            "--model" => url = Some(value()?),
            "--model-name" => name = Some(value()?),
            "--cap" => cap = Some(value()?.parse::<f64>().map_err(|_| "--cap must be a number")?),
            "--price" => {
                let v = value()?;
                let (i_, o) = v.split_once(',').ok_or("--price must be IN,OUT, such as 0.15,0.60")?;
                price = Some((i_.trim().parse::<f64>().map_err(|_| "--price must be two numbers")?, o.trim().parse::<f64>().map_err(|_| "--price must be two numbers")?));
            }
            "--key-env" => key_env = value()?,
            "all" => picked.extend(1..=8),
            n => match n.parse::<u32>() {
                Ok(k) if (1..=8).contains(&k) => picked.push(k),
                _ => return Err(format!("unknown argument {n:?}; see --help")),
            },
        }
        i += 1;
    }
    let remote = match url {
        None if name.is_some() || cap.is_some() || price.is_some() => return Err("--model-name, --cap and --price go with --model".into()),
        None => None,
        Some(u) => {
            let model = name.ok_or("--model needs --model-name")?;
            let cap = cap.ok_or("--model needs --cap: the most the run may spend")?;
            let price = price.ok_or("--model needs --price IN,OUT, so the cap can be kept")?;
            if !(cap > 0.0 && cap.is_finite()) || price.0 < 0.0 || price.1 < 0.0 || (price.0 == 0.0 && price.1 == 0.0) {
                return Err("--cap must be above 0, and --price must not be all zero".into());
            }
            Some(Remote { url: Remote::endpoint(&u)?, model, key_env, cap, price, spent: 0.0 })
        }
    };
    if auto && picked.is_empty() {
        picked.extend(1..=8);
    }
    Ok(Options { picked, auto, remote })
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
    if let Some(r) = &options.remote {
        println!("Using the model {} at {}, with a cap of {} (key from ${}).", r.model, r.url, r.cap, r.key_env);
    }
    let mut session = Session { person: if options.auto { Person::Auto } else { Person::Keyboard }, remote: options.remote };
    if options.picked.is_empty() {
        menu(&mut session);
        return;
    }
    let list = scenarios();
    for n in options.picked {
        run_one(&list[(n - 1) as usize], &mut session);
    }
}
