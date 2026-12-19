//! The eval runner (8.5): the owner's ten tasks against a real model, on the fake world, within the
//! cost limits, and a table of the starting numbers. Native only: it calls the model through `curl`.
//!
//! ```text
//! evals estimate --price-in 10 --price-out 40 [--runs 3]
//! evals rescore --from evals-out --price-in 10 --price-out 40 [--tasks 5]
//! evals side --yes --price-in 10 --price-out 40 [--runs 3] [--cap 5] [--out evals-side]
//! evals run --yes --price-in 10 --price-out 40 [--runs 3] [--tasks 1,2] [--model qwen-3.8-27b]
//!           [--url http://athena.oneweb.tech/qwen/v1] [--out evals-out] [--thinking on]
//! evals practice --task 2 --a a.json --b b.json [--current in-use.json] --price-in 10 --price-out 40
//!           [--runs 3] [--older baseline/recordings] [--cap 5 --yes] [--out evals-practice]
//! ```
//!
//! Prices are in baht per million tokens. `estimate` calls no model: it runs the written-down replies
//! and says what a run would cost. `rescore` scores saved recordings again under today's checks,
//! giving the model's recorded replies back in order: no model is called. `side` compares one agent
//! with three helpers on Part 13's suppliers' task, side by side, with the model, under `--cap`
//! baht in all (5 unless given) and the month's limit. `run` calls the model and needs `--yes`. A key, if the server
//! needs one, is read from the environment variable `MICROAGENT_EVAL_KEY` and given to curl in a
//! file, never on its command line. What a month has spent is kept in `<out>/ledger.json`.
//!
//! `practice` (Part 16) tries two changed versions of an improvement (`--a`, `--b`: JSON files)
//! on one task beside the improvements in use (`--current`: a JSON list, as the person agreed to
//! them). A version that helps must also pass the older tasks' saved runs (`--older`, by default
//! the baseline recordings). Without `--yes` it calls no model and says what it would cost. With `--yes` it needs
//! `--cap`, the most it may spend in baht, and stops before passing it or the month's limit.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(e) = native::main() {
        eprintln!("evals: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use microagent::{Improvement, Improvements, ModelRequest, Price, Reply};
    use microagent_evals::{rescore, run_suite, run_suppliers, tasks, worst_request, Budget, Choice, Model, Practice, Recording, Saved, Scripted, Table};
    use serde_json::{json, Value};

    const THINKING_OFF: &str = r#"{"chat_template_kwargs": {"enable_thinking": false}}"#;

    struct Args {
        cmd: String,
        flags: BTreeMap<String, String>,
    }

    impl Args {
        fn get(&self, k: &str) -> Option<&str> {
            self.flags.get(k).map(String::as_str)
        }
        fn num(&self, k: &str) -> Result<Option<f64>, String> {
            self.get(k).map(|v| v.parse::<f64>().map_err(|_| format!("--{k} must be a number"))).transpose()
        }
    }

    fn args() -> Result<Args, String> {
        let mut it = std::env::args().skip(1);
        let cmd = it.next().ok_or("say estimate or run")?;
        let mut flags = BTreeMap::new();
        while let Some(a) = it.next() {
            let k = a.strip_prefix("--").ok_or_else(|| format!("unexpected {a}"))?.to_owned();
            if k == "yes" {
                flags.insert(k, "true".into());
            } else {
                flags.insert(k.clone(), it.next().ok_or_else(|| format!("--{k} needs a value"))?);
            }
        }
        Ok(Args { cmd, flags })
    }

    /// This month, as `YYYY-MM`, from the clock (UTC).
    fn month() -> String {
        let days = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
        // Civil from days (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        format!("{y:04}-{m:02}")
    }

    fn ledger_path(out: &Path) -> PathBuf {
        out.join("ledger.json")
    }

    fn spent_this_month(out: &Path) -> f64 {
        fs::read_to_string(ledger_path(out)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v[month()].as_f64()).unwrap_or(0.0)
    }

    fn add_to_ledger(out: &Path, cost: f64) -> Result<(), String> {
        let p = ledger_path(out);
        let mut v: Value = fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}));
        let m = month();
        v[&m] = json!(v[&m].as_f64().unwrap_or(0.0) + cost);
        fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).map_err(|e| format!("cannot write {}: {e}", p.display()))
    }

    fn price(a: &Args) -> Result<Price, String> {
        let input = a.num("price-in")?.ok_or("--price-in is needed: baht per million tokens in (0 for a free server)")?;
        let output = a.num("price-out")?.ok_or("--price-out is needed: baht per million tokens out")?;
        let cached = a.num("price-cached")?.unwrap_or(input);
        Ok(Price { input, cached, output })
    }

    fn chosen(a: &Args) -> Result<Vec<tasks::EvalTask>, String> {
        let all = tasks::all();
        match a.get("tasks") {
            None => Ok(all),
            Some(list) => {
                let ids: Vec<u32> = list.split(',').map(|s| s.trim().parse().map_err(|_| format!("--tasks: {s} is not a task number"))).collect::<Result<_, _>>()?;
                Ok(all.into_iter().filter(|t| ids.contains(&t.id)).collect())
            }
        }
    }

    fn names(ts: &[tasks::EvalTask]) -> Vec<(u32, &'static str)> {
        ts.iter().map(|t| (t.id, t.name)).collect()
    }

    /// A model behind an OpenAI-compatible server, called with curl.
    struct Server {
        url: String,
        model: String,
        extra: Value,
        dir: PathBuf,
        key: Option<String>,
    }

    impl Model for Server {
        fn ask(&mut self, req: &ModelRequest) -> Result<Reply, String> {
            let mut body = req.openai_body(&self.model);
            body["max_tokens"] = json!(req.max_tokens);
            body["temperature"] = json!(0);
            if let Some(o) = self.extra.as_object() {
                for (k, v) in o {
                    body[k] = v.clone();
                }
            }
            let file = self.dir.join(".request.json");
            fs::write(&file, body.to_string()).map_err(|e| e.to_string())?;
            let mut cmd = Command::new("curl");
            cmd.args(["-sS", "--max-time", "600", "-X", "POST", &format!("{}/chat/completions", self.url), "-H", "Content-Type: application/json"]);
            let headers = self.dir.join(".headers");
            if let Some(k) = &self.key {
                fs::write(&headers, format!("Authorization: Bearer {k}\n")).map_err(|e| e.to_string())?;
                cmd.arg("-H").arg(format!("@{}", headers.display()));
            }
            cmd.arg("--data-binary").arg(format!("@{}", file.display()));
            let started = Instant::now();
            let out = cmd.output().map_err(|e| format!("cannot run curl: {e}"));
            let _ = fs::remove_file(&headers);
            let out = out?;
            let ms = started.elapsed().as_millis() as u64;
            if !out.status.success() {
                return Err(format!("curl failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| format!("the server did not give JSON: {}", String::from_utf8_lossy(&out.stdout).chars().take(300).collect::<String>()))?;
            if let Some(err) = v.get("error") {
                return Err(err["message"].as_str().map(str::to_owned).unwrap_or_else(|| err.to_string()));
            }
            Ok(Reply::from_openai(&v)?.ms(ms))
        }
    }

    /// What one run of the tasks would cost by their written-down replies, and with room for a real
    /// model, which reads and writes more: three times as much.
    fn estimate(ts: &[tasks::EvalTask], price: Price) -> (Table, f64) {
        let table = run_suite(ts, 1, |t, _| Scripted::new(&t.script), price, Budget { per_run: f64::MAX, per_month: f64::MAX, spent_month: 0.0 }, |_, _, _| {});
        let one = table.spent();
        (table, one * 3.0)
    }

    fn improvement(path: &str) -> Result<Improvement, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        Improvement::parse(&text).map_err(|e| format!("{path}: {e}"))
    }

    /// The improvements in use, as the person agreed to them: a JSON list.
    fn in_use(path: Option<&str>) -> Result<Improvements, String> {
        let mut on = Improvements::new();
        let Some(path) = path else { return Ok(on) };
        let v: Value = serde_json::from_str(&fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?).map_err(|e| format!("{path}: {e}"))?;
        for (i, x) in v.as_array().ok_or_else(|| format!("{path} must be a list of improvements"))?.iter().enumerate() {
            let agreed = Improvement::from_json(x).map_err(|e| format!("{path}[{i}]: {e}"))?;
            on.install(agreed.clone(), &agreed).map_err(|e| format!("{path}[{i}]: {e}"))?;
        }
        Ok(on)
    }

    /// The saved runs a change must also pass: the baseline recordings, one file per task.
    const BASELINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/baseline/recordings");

    /// Reads `task-<n>.json` (or `round-<r>-task-<n>.json`) from a folder.
    fn saved<'a>(all: &'a [tasks::EvalTask], dir: &str) -> Result<Vec<Saved<'a>>, String> {
        let mut out = Vec::new();
        let mut files: Vec<PathBuf> = fs::read_dir(dir).map_err(|e| format!("cannot read {dir}: {e}"))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
        files.sort();
        for f in files {
            let Some(name) = f.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
            let Some(id) = name.strip_suffix(".json").and_then(|n| n.rsplit("task-").next()).and_then(|n| n.parse::<u32>().ok()) else { continue };
            let Some(task) = all.iter().find(|t| t.id == id) else { continue };
            let v: Value = serde_json::from_str(&fs::read_to_string(&f).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", f.display()))?;
            out.push(Saved { task, name, recording: Recording::from_json(&v)? });
        }
        Ok(out)
    }

    fn practice(a: &Args) -> Result<(), String> {
        let out = PathBuf::from(a.get("out").unwrap_or("evals-practice"));
        let runs = a.num("runs")?.unwrap_or(3.0) as u32;
        let price = price(a)?;
        let id: u32 = a.get("task").ok_or("--task names the task to practise")?.parse().map_err(|_| "--task must be a task number")?;
        let all = tasks::all();
        let task = all.iter().find(|t| t.id == id).ok_or_else(|| format!("there is no task {id}"))?;
        let p = Practice {
            task,
            current: in_use(a.get("current"))?,
            a: improvement(a.get("a").ok_or("--a names the first changed version")?)?,
            b: improvement(a.get("b").ok_or("--b names the second changed version")?)?,
            runs,
            price,
            cap: f64::MAX,
            older: saved(&all, a.get("older").unwrap_or(BASELINE))?,
        };
        // At most: the task for each side, and the older tasks for both versions; by the written-down
        // replies, reckoned at three times for a real model.
        let (n, written) = p.most();
        let expected = written * 3.0;
        let spent = spent_this_month(&out);
        let budget = Budget::center(spent);
        println!(
            "Practice on task {id}: at most {n} run(s): {runs} a side on the task, then {runs} of each of {} older task(s) for each version that helps. With the written-down replies they cost {written:.2} baht; a real model is reckoned at three times that: {expected:.2} baht. One request costs at most {:.2} baht. Spent this month ({}): {spent:.2} of {:.0} baht.",
            p.older.iter().map(|s| s.task.id).filter(|t| *t != id).collect::<std::collections::BTreeSet<_>>().len(),
            worst_request(price),
            month(),
            budget.per_month
        );
        if a.get("yes").is_none() {
            println!("No model was called. To run it, add --cap <baht> and --yes once the owner has agreed.");
            return Ok(());
        }
        let cap = a.num("cap")?.ok_or("--cap is needed: the most this practice may spend, in baht, as the owner set it")?;
        let cap = cap.min(budget.left(0.0));
        if cap <= 2.0 * worst_request(price) {
            return Err(format!("not started: a cap of {cap:.2} baht leaves no room for one run"));
        }
        let model = a.get("model").unwrap_or("qwen-3.8-27b").to_owned();
        let url = a.get("url").unwrap_or("http://athena.oneweb.tech/qwen/v1").trim_end_matches('/').trim_end_matches("/chat/completions").to_owned();
        let extra: Value = serde_json::from_str(THINKING_OFF).unwrap();
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let key = std::env::var("MICROAGENT_EVAL_KEY").ok().filter(|k| !k.is_empty());
        let p = Practice { cap, ..p };
        let done = p.run(|_, _, _| Server { url: url.clone(), model: model.clone(), extra: extra.clone(), dir: out.clone(), key: key.clone() });
        let _ = fs::remove_file(out.join(".request.json"));
        add_to_ledger(&out, done.spent)?;
        let mut md = format!("# Practice on task {id}\n\nModel `{model}` at {url}, {runs} run(s) a side, cap {cap:.2} baht, {}.\n\n| Side | Passed | Runs | Mean cost (baht) | Refused |\n|---|---|---|---|---|\n", month());
        for t in &done.tried {
            md += &format!("| {} | {} | {} | {:.2} | {} |\n", t.side, t.passed(), t.target.len(), t.mean_cost(), t.refused.as_deref().unwrap_or(""));
        }
        for t in done.tried.iter().filter(|t| !t.older.is_empty()) {
            md += &format!("\nOlder tasks with version {}:\n\n| Task | Passed | Runs | Saved runs passing |\n|---|---|---|---|\n", t.side);
            for o in &t.older {
                md += &format!("| {} | {} | {} | {} of {} |\n", o.task, o.passed(), o.after.len(), o.before.0, o.before.1);
            }
        }
        md += &format!("\n{}\n\nTotal cost: {:.2} baht.\n", done.why, done.spent);
        if let Some(why) = &done.stopped {
            md += &format!("\n{why}\n");
        }
        if let Choice::Take(side) = done.choice {
            md += &format!("\nNothing is used until the person says yes to version {side}.\n");
        }
        fs::write(out.join("practice.md"), &md).map_err(|e| e.to_string())?;
        println!("\n{md}");
        Ok(())
    }

    pub fn main() -> Result<(), String> {
        let a = args()?;
        if a.cmd == "practice" {
            return practice(&a);
        }
        let out = PathBuf::from(a.get("out").unwrap_or("evals-out"));
        let runs = a.num("runs")?.unwrap_or(3.0) as u32;
        let ts = chosen(&a)?;
        let price = price(&a)?;
        let spent = spent_this_month(&out);
        let budget = Budget::center(spent);
        let (scripted, expected_run) = estimate(&ts, price);
        let tokens: u64 = scripted.scores.iter().map(|s| s.tokens.total()).sum();
        println!(
            "{} task(s), {runs} run(s). With the written-down replies one run uses {tokens} tokens and costs {:.2} baht; a real model is reckoned at three times that: {:.2} baht a run, {:.2} for all {runs}. One request costs at most {:.2} baht. Spent this month ({}): {:.2} of {:.0} baht.",
            ts.len(),
            scripted.spent(),
            expected_run,
            expected_run * runs as f64,
            worst_request(price),
            month(),
            spent,
            budget.per_month
        );
        budget.allows(expected_run).map_err(|e| format!("not started: {e}"))?;
        if spent + expected_run * runs as f64 > budget.per_month {
            println!("Note: all {runs} runs together may pass the month's limit; the runner stops before it does.");
        }
        match a.cmd.as_str() {
            "estimate" => {
                println!("\n{}", scripted.to_markdown(&names(&ts)));
                Ok(())
            }
            "run" => {
                if a.get("yes").is_none() {
                    return Err("this calls the model and costs money: add --yes once the owner has agreed".into());
                }
                let model = a.get("model").unwrap_or("qwen-3.8-27b").to_owned();
                let url = a.get("url").unwrap_or("http://athena.oneweb.tech/qwen/v1").trim_end_matches('/').trim_end_matches("/chat/completions").to_owned();
                let extra: Value = match (a.get("extra"), a.get("thinking")) {
                    (Some(e), _) => serde_json::from_str(e).map_err(|_| "--extra must be a JSON object")?,
                    (None, Some("on")) => json!({}),
                    _ => serde_json::from_str(THINKING_OFF).unwrap(),
                };
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                let key = std::env::var("MICROAGENT_EVAL_KEY").ok().filter(|k| !k.is_empty());
                let mut saved = Vec::new();
                let table = run_suite(
                    &ts,
                    runs,
                    |_, _| Server { url: url.clone(), model: model.clone(), extra: extra.clone(), dir: out.clone(), key: key.clone() },
                    price,
                    budget,
                    |t, round, rec| {
                        let p = out.join(format!("round-{round}-task-{}.json", t.id));
                        let _ = fs::write(&p, serde_json::to_string_pretty(&rec.to_json()).unwrap());
                        saved.push(p);
                    },
                );
                let _ = fs::remove_file(out.join(".request.json"));
                add_to_ledger(&out, table.spent())?;
                let md = format!("# Starting numbers\n\nModel `{model}` at {url}, {} task(s) x {runs}, prices {:.2}/{:.2} baht per million tokens in/out, {}.\n\n{}", ts.len(), price.input, price.output, month(), table.to_markdown(&names(&ts)));
                fs::write(out.join("table.md"), &md).map_err(|e| e.to_string())?;
                fs::write(out.join("table.json"), serde_json::to_string_pretty(&table.to_json()).unwrap()).map_err(|e| e.to_string())?;
                println!("\n{md}\nRecordings: {} files in {}", saved.len(), out.display());
                Ok(())
            }
            "rescore" => {
                let from = PathBuf::from(a.get("from").ok_or("--from names the folder of recordings")?);
                let mut files: Vec<PathBuf> = fs::read_dir(&from).map_err(|e| e.to_string())?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("round-") && n.ends_with(".json"))).collect();
                files.sort();
                let mut table = Table { scores: Vec::new(), stopped: None };
                for f in files {
                    let v: Value = serde_json::from_str(&fs::read_to_string(&f).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", f.display()))?;
                    let rec = Recording::from_json(&v)?;
                    // By the task's words, or, for a task reworded since, by the number in the file name.
                    let id = f.file_name().and_then(|n| n.to_str()).and_then(|n| n.rsplit("task-").next()).and_then(|n| n.trim_end_matches(".json").parse::<u32>().ok());
                    // A recording keeps the task's words with secrets left out.
                    let same = |t: &&tasks::EvalTask| t.redactor().text(&t.task) == rec.task;
                    let Some(t) = ts.iter().find(same).or_else(|| ts.iter().find(|t| Some(t.id) == id)) else { continue };
                    if !same(&t) {
                        println!("{}: recorded under older words for task {}", f.display(), t.id);
                    }
                    let r = rescore(t, &rec, price);
                    let failed: Vec<&str> = r.score.checks.iter().filter(|c| !c.ok).map(|c| c.name.as_str()).collect();
                    println!("{}: {} differences; failed checks: {:?}", f.display(), r.differences.len(), failed);
                    for d in &r.differences {
                        println!("    {d}");
                    }
                    table.scores.push(r.score);
                }
                println!("\n{}", table.to_markdown(&names(&ts)));
                Ok(())
            }
            "side" => {
                if a.get("yes").is_none() {
                    return Err("this calls the model and costs money: add --yes once the owner has agreed".into());
                }
                let cap = a.num("cap")?.unwrap_or(5.0);
                let model = a.get("model").unwrap_or("qwen-3.8-27b").to_owned();
                let url = a.get("url").unwrap_or("http://athena.oneweb.tech/qwen/v1").trim_end_matches('/').trim_end_matches("/chat/completions").to_owned();
                let extra: Value = serde_json::from_str(THINKING_OFF).unwrap();
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                let key = std::env::var("MICROAGENT_EVAL_KEY").ok().filter(|k| !k.is_empty());
                let worst = worst_request(price);
                let mut spent = 0.0;
                let mut stopped = None;
                // Per side: runs, passes, model rounds, requests, tokens in, out, seconds, cost, helpers made.
                let mut sums = [[0.0f64; 9]; 2];
                'rounds: for round in 1..=runs {
                    for (i, helpers) in [false, true].into_iter().enumerate() {
                        let left = (cap - spent).min(budget.left(spent)) - 2.0 * worst;
                        if left <= 0.0 {
                            stopped = Some(format!("stopped before round {round}: {spent:.2} baht spent, and another run could pass the {cap:.0} baht cap or the month's limit"));
                            break 'rounds;
                        }
                        let server = Server { url: url.clone(), model: model.clone(), extra: extra.clone(), dir: out.clone(), key: key.clone() };
                        let started = Instant::now();
                        let r = run_suppliers(i as u32 + 1, helpers, server, price, left);
                        let secs = started.elapsed().as_secs_f64();
                        spent += r.score.cost;
                        let side = if helpers { "helpers" } else { "one" };
                        let mut v = r.recording.to_json();
                        v["side"] = json!({"helpers": helpers, "rounds": r.rounds.rounds, "model_rounds": r.rounds.model_rounds, "requests": r.rounds.requests, "widest": r.rounds.widest, "seconds": secs, "helpers_made": r.helpers_made, "score": r.score.to_json()});
                        let _ = fs::write(out.join(format!("side-round-{round}-{side}.json")), serde_json::to_string_pretty(&v).unwrap());
                        let failed: Vec<&str> = r.score.checks.iter().filter(|c| !c.ok).map(|c| c.name.as_str()).collect();
                        println!("round {round}, {side}: passed {}, {} model rounds, {} requests, {} helpers made, {:.0} s, {:.2} baht; failed: {failed:?}", r.score.passed(), r.rounds.model_rounds, r.rounds.requests, r.helpers_made, secs, r.score.cost);
                        let row = [1.0, r.score.passed() as u8 as f64, r.rounds.model_rounds as f64, r.score.requests as f64, r.score.tokens.input as f64, r.score.tokens.output as f64, secs, r.score.cost, r.helpers_made as f64];
                        for (k, x) in row.iter().enumerate() {
                            sums[i][k] += x;
                        }
                    }
                }
                let _ = fs::remove_file(out.join(".request.json"));
                add_to_ledger(&out, spent)?;
                let mut md = format!("# One agent or three helpers\n\nModel `{model}` at {url}, Part 13's suppliers' task, {runs} run(s) a side, side by side, prices {:.2}/{:.2} baht per million tokens in/out, {}. Figures are averages per run; time is the wall-clock time with this runner, which asks the model one request at a time.\n\n| Side | Passed | Model rounds | Requests | Tokens in | Tokens out | Time (s) | Cost (baht) | Helpers made |\n|---|---|---|---|---|---|---|---|---|\n", price.input, price.output, month());
                for (i, name) in ["one agent", "three helpers allowed"].iter().enumerate() {
                    let n = sums[i][0].max(1.0);
                    let s = sums[i];
                    md += &format!("| {name} | {}/{} | {:.1} | {:.1} | {:.0} | {:.0} | {:.0} | {:.2} | {:.1} |\n", s[1], s[0], s[2] / n, s[3] / n, s[4] / n, s[5] / n, s[6] / n, s[7] / n, s[8] / n);
                }
                md += &format!("\nTotal cost: {spent:.2} baht.\n");
                if let Some(why) = &stopped {
                    md += &format!("\n{why}\n");
                }
                fs::write(out.join("side.md"), &md).map_err(|e| e.to_string())?;
                println!("\n{md}");
                Ok(())
            }
            other => Err(format!("unknown command {other}: say estimate, rescore, side, practice or run")),
        }
    }
}
