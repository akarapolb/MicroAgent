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
  --max-tokens N     the most output tokens a reply may use (default: what the agent asks, 800).
                     A model that reasons before it answers may need more, such as 4000.
  --timeout SECONDS  the most one model call may take (default 120). A model that reasons
                     for a long time may need more, such as 300.
  --key-env VAR      the environment variable that holds the key (default MICROAGENT_TRY_KEY).
                     The key is never printed, logged or stored.
  --folder PATH      scenario 3 works on a throwaway copy of this folder, with real files
                     (needs --model). Writes and deletes happen only in the copy, which is
                     deleted at the end; your folder is read once and never written. Links,
                     files that may hold secrets, .git, node_modules and target are left out.
                     What the agent reads in the copy is sent to the model.
  --task TEXT        what to ask the agent to do in that folder
  --serve            serve the web page from this computer (127.0.0.1 only), with the agent and
                     the model running here: the key never reaches the page. Prints the address
                     to open, with a token only that page holds. Approvals are your clicks.
                     With --model, the page also has a chat: your own tasks, in a world you pick.
  --port N           the port for --serve (default 8732; 0 for any free one)
  -h, --help         this text
";

struct Options {
    picked: Vec<u32>,
    auto: bool,
    remote: Option<Remote>,
    folder: Option<std::path::PathBuf>,
    task: Option<String>,
    serve: Option<u16>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut picked = Vec::new();
    let (mut auto, mut url, mut name, mut cap, mut price, mut key_env) = (false, None, None, None, None, "MICROAGENT_TRY_KEY".to_owned());
    let (mut folder, mut task, mut serve, mut port, mut max_tokens, mut timeout) = (None, None, false, 8732u16, None, None);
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
            "--max-tokens" => max_tokens = Some(value()?.parse::<u32>().ok().filter(|n| (1..=100_000).contains(n)).ok_or("--max-tokens must be a whole number from 1 to 100000")?),
            "--timeout" => timeout = Some(value()?.parse::<u32>().ok().filter(|n| (1..=3600).contains(n)).ok_or("--timeout must be a whole number of seconds from 1 to 3600")?),
            "--folder" => folder = Some(std::path::PathBuf::from(value()?)),
            "--task" => task = Some(value()?),
            "--serve" => serve = true,
            "--port" => port = value()?.parse::<u16>().map_err(|_| "--port must be a number from 0 to 65535")?,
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
        None if max_tokens.is_some() => return Err("--max-tokens goes with --model".into()),
        None if timeout.is_some() => return Err("--timeout goes with --model".into()),
        None => None,
        Some(u) => {
            let model = name.ok_or("--model needs --model-name")?;
            let cap = cap.ok_or("--model needs --cap: the most the run may spend")?;
            let price = price.ok_or("--model needs --price IN,OUT, so the cap can be kept")?;
            if !(cap > 0.0 && cap.is_finite()) || price.0 < 0.0 || price.1 < 0.0 || (price.0 == 0.0 && price.1 == 0.0) {
                return Err("--cap must be above 0, and --price must not be all zero".into());
            }
            Some(Remote { url: Remote::endpoint(&u)?, model, key_env, cap, price, spent: 0.0, max_tokens, timeout })
        }
    };
    if folder.is_some() && remote.is_none() {
        return Err("--folder needs --model: the scripted model only knows the sample notes".into());
    }
    if task.is_some() && folder.is_none() {
        return Err("--task goes with --folder".into());
    }
    if let Some(f) = &folder {
        if !f.is_dir() {
            return Err(format!("--folder {} is not a folder", f.display()));
        }
    }
    if serve && (auto || !picked.is_empty()) {
        return Err("--serve runs the page, where you pick the scenarios and answer every ask: no --auto, no numbers".into());
    }
    if auto && picked.is_empty() {
        picked.extend(1..=8);
    }
    Ok(Options { picked, auto, remote, folder, task, serve: serve.then_some(port) })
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
    if let Some(port) = options.serve {
        let web = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/web"));
        if !web.join("index.html").is_file() {
            eprintln!("microagent-try: the page is not at {}", web.display());
            std::process::exit(2);
        }
        if let Err(e) = microagent_try::serve::Server::new(web, options.remote, options.folder, options.task).run(port) {
            eprintln!("microagent-try: cannot serve on 127.0.0.1:{port}: {e}");
            std::process::exit(1);
        }
        return;
    }
    let mut session = Session { person: if options.auto { Person::Auto } else { Person::Keyboard }, remote: options.remote, folder: options.folder, task: options.task };
    if options.picked.is_empty() {
        menu(&mut session);
        return;
    }
    let list = scenarios();
    for n in options.picked {
        run_one(&list[(n - 1) as usize], &mut session);
    }
}
