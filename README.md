# MicroAgent

A tiny agent loop you can embed in any app. **You bring the model and the tools. MicroAgent brings the plan, the approvals, the limits and a snapshot you can resume from.**

- **No I/O.** It never calls a model and never runs a tool. It tells you what to do next, and you tell it what happened. It fits a blocking program, async code, a GUI that waits for a click, a server, or WebAssembly.
- **One dependency** (`serde_json`). MIT licensed.
- **Any model.** The model only has to return text. It answers with one small JSON object per turn, so no function-calling API is needed.
- **Safe by default.** The model proposes a plan and you approve it once. Every tool has a risk class, and a policy says which ones need a yes before they run. Money always asks.

## Try it

```sh
cargo run -p microagent-try
```

A playground with eight short scenarios, offline: a scripted model and a fake shop, folder,
terminal and MCP server, so it needs no key, costs nothing and runs the same every time. It prints
each step the host sees (plan, inspect, run, approve, hand over, done) and asks you at every
approval, offering only the answers the gate allows: a purchase where the card is handed to you,
a page that tries to send your address away, files, a hidden `rm`, a plugin from an MCP server, a
plan with places, a restart in the middle of a call, and the same purchase over JSON. Each
scenario is one commented file in `crates/microagent-try/src/scenarios/`, to read or copy.

- `cargo run -p microagent-try -- 2 7` runs scenarios 2 and 7.
- `--auto` runs them all without you, for CI. It says no to every ask, so it never approves
  anything (it says yes to each plan's steps only, which on its own lets nothing that asks run).
- `--model https://.../v1 --model-name NAME --cap 0.50 --price 0.15,0.60` uses a real
  OpenAI-compatible model in the same fake world, with a cost cap. The key is read from
  `MICROAGENT_TRY_KEY` (or `--key-env VAR`) and never printed or stored.
- `--folder PATH` (with `--model`) runs scenario 3 on a throwaway copy of a real folder, so the
  writes, overwrites and deletes really happen, but only in the copy. Your folder is read once,
  to copy it, and never written. Links, files that may hold secrets, `.git`, `node_modules` and
  `target` are left out, and so is anything past 300 files or 20 MB. The last line says what
  changed in the copy, and then the copy is deleted (one left by a stopped run is deleted by a
  later run after 12 hours). What the agent reads there is sent to the model. `--task TEXT`
  says what to ask it to do.

### In a browser

The same scenarios, compiled to WebAssembly, as one static page (`crates/microagent-try/web`):
approvals are cards with only the offered answers, the card field is handed to you, and a side
panel shows every JSON message (`step_json` out, `apply_json` in) and the permissions held, with a
button that takes one back (`revoke_json`). Offline only: there is no real model in the page, so
no key ever sits in it. To build it you need the `wasm32-unknown-unknown` target and the
`wasm-bindgen` command-line tool at the version pinned in `crates/microagent-try/web/Cargo.toml`
(0.2.129):

```sh
cargo build -p microagent-try-web --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir crates/microagent-try/web/pkg target/wasm32-unknown-unknown/release/microagent_try_web.wasm
```

Then serve the `crates/microagent-try/web` folder from any static host and open it, for example
`python -m http.server -d crates/microagent-try/web` and http://localhost:8000. Browsers do not
load WebAssembly from a `file://` page. The folder (with its `pkg/`) can go to GitHub Pages as it
is: every path in it is relative. `node test/run.mjs` in that folder runs every scenario to its
end in a headless Edge or Chrome; it needs `playwright-core` and downloads no browser.

### In a browser, with a real model

```sh
cargo run -p microagent-try -- --serve --model https://.../v1 --model-name NAME --cap 0.50 --price 0.15,0.60
```

`--serve` serves the same page from this computer, on 127.0.0.1 only, and runs the agent and the
model in that process. The page sends only the same step and answer JSON, so the key stays in
the process's environment and never reaches the page. The address it prints carries a token
after `#`, made fresh at each start; the page keeps it for that tab and sends it with each call,
and a call without it, from another site or for another host name, is refused. Add `--folder` to
run scenario 3 on a copy of a real folder. Without `--model` it serves the scripted scenarios.
`--port N` picks the port (8732 by default). The page's own files are enough: `pkg/` is needed
only offline. With `MICROAGENT_TRY_BIN` set to a built `microagent-try`, `node test/run.mjs`
also runs every scenario through `--serve`, scenario 3 on a real folder, and a chat, each with a
fake model on 127.0.0.1.

With a model, the page opens on **Chat**: give the agent your own tasks, one message after
another, to see how the loop behaves with your model. Pick a world first: the fake shop, a notes
folder, a terminal, a plugin from an MCP server, or the copy of your `--folder`. Each message
shows the plan, every tool call with its facts and result, and a card for each thing that needs
your OK; the inspector shows the permissions held and every message on the wire. A follow-up goes
to the same agent and world (`Config::chat`, `{"do":"say"}`), and a permission given "for this
task" ends with its message. **New chat** drops the agent and its world, and deletes the copy of
a folder.

The agent works one step at a time: one model call, or one call carried out. While it works, the
send button is **Stop** (or press Esc). The model's answer shows as it writes it (the chat asks
for a stream; a model that cannot stream answers all at once). Stop ends a model call at once,
counting the most it could have cost, or else takes effect after the step under way; it ends the
message with `{"do":"stop"}`, and its permissions with it. A call the agent was waiting to make
is told it never ran. **Retry** sends your last message again, to the same agent; the world keeps
what the stopped try did.

A model that reasons before it answers may use up its output tokens (800 a reply, by default)
and answer with nothing; the message then stops and says so. Give it more with `--max-tokens 4000`,
or turn its reasoning off. One model call may take 120 seconds; a slow one that is still
reasoning stops with a note, and `--timeout 300` gives it longer.

Each reply says what its model calls cost, by `--price`. **Export** downloads the conversation as
JSON: each message with every step on the wire, its answer, its world line and its cost. It holds
what the page shows, so never the key; it may hold what the model typed, as the inspector does.

## The whole contract

Implement `Host` (three functions, two optional) and call `run`:

```rust
use microagent::{run, Agent, Config, Host, Kind, ModelRequest, Risk, Tool, ToolCall, ToolOutput};

struct MyApp;

impl Host for MyApp {
    // 1. Call your model. Send req.system and req.prompt; return its text.
    fn ask_model(&mut self, req: &ModelRequest) -> Result<String, String> { todo!() }

    // 2. Run a tool the model asked for. Return what happened, as text.
    fn run_tool(&mut self, call: &ToolCall) -> ToolOutput { todo!() }

    // 3. (optional) let a person approve the plan, and any call the policy says must ask.
    // fn approve_plan(&mut self, plan: &[String]) -> bool { true }
    // fn approve_call(&mut self, call: &ToolCall) -> bool { true }
}

let tools = vec![
    Tool::new("read_file", "Read a text file").arg("path", Kind::Text, "Where it is").risk(Risk::Read),
    Tool::new("write_file", "Write a text file").arg("path", Kind::Text, "Where").arg("text", Kind::Text, "Its text").risk(Risk::Write),
];
let mut agent = Agent::new(Config::default(), tools);
let outcome = run(&mut agent, &mut MyApp, "Copy notes.txt to backup.txt", "Files: notes.txt");
println!("{}: {}", outcome.stop.label(), outcome.summary);
```

That is everything. The rest is optional.

## Describing a tool

```rust
Tool::new("send_invoice", "Email an invoice to a customer")
    .arg("customer", Kind::Text, "Customer id")        // required
    .opt("note", Kind::Text, "A line for the email")   // optional
    .risk(Risk::Outside)                               // Read, Create, Write, Outside, Money, Delete or Sign
    .validate(|args| { /* your own limits; return the args or a sentence for the model */ Ok(args.clone()) })
```

MicroAgent checks the arguments against what you declared (right names, right types, numbers given as text become numbers, unknown extras are dropped) before your `run_tool` ever sees them. If the model gets them wrong, it is told what was wrong and tries again.

| Risk | Meaning | Cautious policy (default) |
| --- | --- | --- |
| `Read` | Looks, changes nothing | runs |
| `Create` | Makes something new, changes nothing that exists | runs |
| `Write` | Changes something in your app | asks |
| `Outside` | Acts outside your app (email, another service) | asks |
| `Money` | Moves money | **always asks** |
| `Delete` | Deletes something, or replaces it so the old one is lost | **always asks** |
| `Sign` | Signs, agrees or commits in the person's name | **always asks** |

`Policy::TRUSTING` lets `Write` run too. Build your own `Policy` for anything else.

## Driving it yourself (async, UIs, other languages)

`Agent` is a state machine. Every method returns the next `Step`:

```rust
let mut step = agent.start("the task", "what the model should know first");
loop {
    step = match step {
        Step::Ask(req)   => match my_model(&req) { Ok(text) => agent.reply(&text), Err(e) => agent.fail(&e) },
        Step::Plan(plan) => agent.approve_plan(show_and_ask(&plan)),
        Step::Run(call)  => {
            let out = if call.ask && !person_says_yes(&call) { ToolOutput::declined() } else { run_my_tool(&call) };
            agent.result(call.id, out)
        }
        Step::Question(q) => agent.answer(&ask_the_person(&q)),   // only with Agent::with_questions
        Step::Done(outcome) => break,
        _ => agent.unsupported(),   // steps a later version adds: never runs anything, never means yes
    };
}
```

Wait on a click, an HTTP call or a queue between any two steps. Calling a method at the wrong time is harmless: you get the step the agent is waiting on.

## Surviving a restart

```rust
let saved: String = agent.snapshot();                           // JSON text: keep it anywhere
let mut agent = Agent::restore(Config::default(), tools, &saved)?;
let step = agent.resume();                                      // exactly where it left off
```

## Verifying a result

When the model says it is done, check the work. If it is wrong, send it back:

```rust
if let Step::Done(o) = step {
    if let Some(problem) = my_check() { step = agent.reject_final(&problem); }
}
```

## Specialists and recipes

A **specialist** is a helper with its own tools and instructions. Give the agent some and the model can hand work over:

```rust
let crew = vec![
    Specialist::new("reader", "Looks things up").tools(&["read_file"]).instructions("Only look; never change anything."),
    Specialist::new("writer", "Saves files").tools(&["write_file"]),
];
let mut agent = Agent::new(Config::default(), tools).with_specialists(crew);
```

The model gets a `delegate` tool. `run` carries it out with a child agent that has only that specialist's tools, needs no plan of its own, and shares your host (model, tools, approvals); the child's summary comes back as the result. Driving it yourself, call `agent.start_child(&call)` for a `delegate` call and give the parent `agent.result(..)` when the child is done. Delegations run one at a time.

A **recipe** is a task you run again, with blanks to fill. It is plain data, so your app can store, edit and share them:

```rust
let r = Recipe::new("monthly", "Summarise spending for {month} and flag anything over {limit}")
    .param("month", "Which month").param("limit", "The limit").only_tools(&["read_file"]);
let task = r.fill(&[("month", "September"), ("limit", "50,000")])?;
let mut agent = Agent::new(Config::default(), r.tools_for(&all_tools));
```

## Memory and schedules

**Memory.** `Agent::new(..).with_memory(notes)` shows the model the notes you saved from earlier tasks and gives it a `remember` tool. The agent handles that tool itself (there is nothing for your app to run); when the task ends, store `agent.new_notes()` and pass them back next time. Only the newest 20 notes are shown, each cut to 300 characters.

**Triggers.** `Trigger::Every { minutes }`, `Daily { hour, minute }` and `Weekly { day, hour, minute }` say whether something is due: `trigger.due(last_run_ms, now_ms, utc_offset_minutes)`. It is plain arithmetic: your app owns the clock and decides what "due" does (run it, or only tell the person). Pass the time a schedule was made as its first `last_run_ms`, so a daily 09:00 created at 10:00 first fires tomorrow.

## Skills

A **skill** is an instruction pack in the open [Agent Skills](https://agentskills.io) format: a `SKILL.md` file with a `name` and a `description` in its header, then the instructions. Give the agent some and the model sees only each skill's name and description; it reads the full text with a `use_skill` tool when one fits the task, so a long guide costs nothing until it is used.

```rust
let skill = Skill::parse(&std::fs::read_to_string("slide-craft/SKILL.md")?)?;
let agent = Agent::new(Config::default(), tools).with_skills(vec![skill]);
```

The agent handles `use_skill` itself (there is nothing for your app to run), a task loads at most six, and loading is not counted against the call limit. Skills are plain text from whoever wrote them: read a skill before you add it, as you would any instructions you give the model.

## Approvals, questions and files

- **A call in words.** `Tool::new(..).summary(|args| format!("File a purchase request for {} baht", args["amount"]))` puts a readable line on `ToolCall::summary`, for the approval card a person sees when `call.ask` is true. Without one it is the tool name and its arguments.
- **Asking the person.** `Agent::with_questions()` lets the model ask a short question when it cannot go on without the answer. It comes out as `Step::Question(text)`; wait as long as you like, then `agent.answer(text)`. A question is not a tool call and costs nothing against `max_calls`; a snapshot taken while waiting resumes at the question. With `run`, implement `Host::ask_person` (the default says the person cannot be asked, and the model carries on). `Config::question_help` puts your own words on the tool, for example to let the model ask several questions in one call, one to a line.
- **Files with the task.** `agent.start_with(task, context, vec![Attachment { name, mime, data }])` puts the files on every `ModelRequest::attachments`, for a model that can read images or scans. They are kept in the snapshot.
- **The whole final reply.** `Outcome::data` is the model's final object, so a chart request or a source list it put beside `final` is not lost; `Outcome::summary` is still its text.
- **Specialists side by side.** `delegate` calls may share a `{"tools":[...]}` reply (see below); the host drives each child agent (`start_child`) at the same time.
- **Streaming the answer.** `FinalStream` pulls the text of `{"final":"..."}` out of a reply while it is still arriving, decoding escapes as they complete: `let text = stream.feed(chunk);`.

## Pictures a tool gives back

A tool can give back pictures with its words, so a model that can see them checks its own work: a page as it is drawn, a chart it made.

```rust
fn run_tool(&mut self, call: &ToolCall) -> ToolOutput {
    let png = draw_page(&call.args); // base64, as your model call expects
    ToolOutput::ok("Page 3 as it is drawn:")
        .with_pictures(vec![Attachment { name: "page-3.png".into(), mime: "image/png".into(), data: png }])
}
```

The next `ModelRequest` carries it in `pictures`, with its place in the prompt: right after a line that names it, `[picture: page-3.png]`, under the result's words. `request.parts()` cuts the prompt there into text and pictures, in order, for a model call that takes a message as a list of parts (text blocks and image blocks); a model that reads words only sees the lines. A picture stays in view with its result, but only the newest `Config::max_pictures` are shown (4 by default; a picture costs a model far more than words): an older one's line says it is no longer shown, and it is dropped, from the snapshot too. `agent.forget_pictures()` drops them all, for an app that changed what a picture may show, and `agent.snapshot_without_pictures()` keeps the state without them, for an app that must not store what a picture shows (restored from it, the pictures are no longer shown). A summary request carries none.

## Several calls at once

Lookups that don't depend on each other can come in one reply. Set `Config::max_batch` above 1 (default 1, one call per reply) and the model may answer `{"tools":[{"tool":"read","args":{..}},{"tool":"read","args":{..}}]}`:

```rust
let cfg = Config { max_batch: 4, ..Config::default() };
// ...
Step::Run(call) => {
    let rest = agent.queued().to_vec();       // the other calls of this batch, in order
    let results = run_all_at_once(&call, &rest);  // your app may run them side by side
    // then give each result with agent.result(id, out) as the agent asks for it
}
```

Each call is still its own `Step::Run`, with its own policy check and approval, and counts against `max_calls` (a batch that would pass the limit is cut short). The model sees all the results together in its next turn. `remember`, `use_skill` and `ask_user` go in a reply of their own. A snapshot taken in the middle of a batch resumes in the middle of it.

## Looking and asking before the plan

By default nothing happens before the plan is approved: a tool call, a skill, even a question to the person is sent back with "make a plan first". For an agent you talk to, that means it plans blind. Two settings loosen it, and only it:

- `Config::look_first`: until the plan is approved the model may call tools that only read (`Risk::Read`), load skills and ask the person questions. Anything that changes something still waits for the plan.
- `Config::small_edits`: how many calls that change something in your app (`Risk::Write`) the model may make before the plan, so that a small edit needs none. Making something new (`Risk::Create`), reaching outside the app, money and handing work to a specialist always wait for the plan.

The model is told what it may do first. Calls made before the plan are not counted as steps of it when the "done too early" check compares the calls with the plan. Both settings are off by default.

## Conversations

An `Agent` is one task. With `Config { chat: true, .. }` it is one conversation: after it has finished, the person says something more with `agent.say(text, context)` (or `microagent::say(&mut agent, &mut host, text, context)` with a `Host`) and the agent goes on with the history it has.

```rust
let cfg = Config { chat: true, look_first: true, small_edits: 3, ..Config::default() };
let mut agent = Agent::new(cfg, tools).with_questions();
let mut step = agent.start("Which notes mention the budget?", "Open: notes a, b");
// ... drive it to Step::Done as usual, then, when the person writes again:
step = agent.say("Shorten the first one", "Open: notes a, b");
```

What the person says, the model's replies, the plan and its approval, the questions and the answers are kept as a transcript the model reads (`Person:`, `You:` and `Result:` lines) in place of the single `Task:` line, with `context` (what is open now) above it. A new message starts like a new task: the plan, its approval, the count of calls and the small edits allowed start again. The transcript stays inside `history_chars` and, with `summarize`, folds into a summary of the conversation; what the person said last is always in front of the model, even when the steps after it have pushed it out of the history. A task that ended badly (the call limit, Stop, a plan the person did not approve) is told to the model, and the conversation goes on from there. A skill whose text is no longer in front of the model is given again when it is asked for.

`snapshot` and `restore` keep a conversation. Give `restore` the config of the moment, with its policy and tools: the person may have switched between asking and allowing changes since the last message. `say` before `start` is the start; while the agent is busy, or without `chat`, it returns the step the agent is waiting on. A specialist is not a conversation: it does one piece of work, as before.

## Browser use and extensions (new)

An extension is a set of tools that can say what each of its calls would do: the browser is the
first. The agent does not decide that a call is fine because the extension says so; the extension
describes the call (what it does, where, the facts a yes depends on, the text it would send) and a
fixed gate in the library decides. No extension, guard or host setting can go below the floor:

| The call would | What happens |
|---|---|
| only look | runs |
| act on a site (a link, a button) | asks, or runs under a permission the person gave for that exact site |
| buy, send, delete, overwrite, sign | asks every time; only "once" or "no" is offered |
| type into a password, card or bank field | handed over: only the person types it |
| send text after private text was read | asks every time, showing the exact text |
| open an address the person never gave, or seen only on another site | counts as sending |

```rust
let mut agent = Agent::new(Config::default(), my_tools)
    .with_extensions(vec![Box::new(my_browser)], Rules::default(), stored_always_permissions)?;
```

Three more steps can come, each with its own number, so an old or repeated yes is refused:

- `Step::Inspect`: look at what the call is for, as it is now (the button, its label, the total),
  and give the facts with `agent.facts(id, Ok(facts))`.
- `Step::Approve`: show `judged` to the person and give their answer with `agent.decide(id, answer)`.
  Only the answers in `offers` are taken.
- `Step::HandOver`: let the person do it, then `agent.handed(id, Ended::Done)`.

The `Step::Run` that follows carries `judged.inspected`: compare it with the page just before
acting, and call `agent.changed(id)` if it differs; the call is judged again, and a yes holds only
for exactly the same thing. Results can say what they contain with `ToolOutput::marked` (from
outside, private, private to one site); anything not marked counts as both, which only means more
asks. If the person stops the task while a call may have happened, it is in `Outcome::unsettled`.

**Saving.** Save with `snapshot()` after you get a `Step::Run` for an extension's call and before
you carry it out, and keep the newest `revision()`. Bring the task back with
`Agent::open(cfg, tools, snapshot, Reopen::new(extensions).sealed(true).latest(rev))`. A call
that had been handed to you comes back as `Step::Check`, never as a second `Run`: find out what
became of it and give its result, or `settle` it. Sign or otherwise seal the snapshot yourself;
open one whose seal you have not checked with `sealed(false)`, and its permissions, kept yeses,
known addresses and plan approval are dropped. `Agent::restore` still works for tasks without
extensions. Snapshots are now written as version 2; version 1 is still read.

**Specialists.** With extensions, the agent runs `delegate` itself: you see the specialist's steps
from the same `Agent`, each with its `agent` number, and they pass the same gate with the same
permissions. `agent.specialist()` names the one at work.

**Other languages.** `agent.step_json(&step)` writes any step as one JSON message, and
`agent.apply_json(answer)` takes any answer, such as `{"do":"decide","id":12,"answer":"once"}`.
`agent.grants_json()` lists the permissions held, and
`agent.revoke_json(permission)` takes one back.

The extension contract (`Extension`) stays unstable until 1.0. `cargo run --example shop` buys
ink in a fake shop and prints every step; the design is in `docs/contract.md`.

## Plugins (new)

A plugin is a set of tools described by a manifest, which your app carries out. The kernel judges
each call from the manifest, under a ceiling your app sets, and a plugin can never loosen anything:

```rust
let manifest = Manifest::parse(&manifest_json)?;
// The person agrees at install, and again when an update asks for more.
let review = manifest.review(stored_agreed.as_ref());
if review.needs_yes() { /* show review.more and review.other, ask, store what they agreed to */ }
let plugin = Plugin::new(manifest, &agreed, Ceiling::new(&[Effect::Look, Effect::Act]))?;
let agent = Agent::new(cfg, my_tools).with_extensions(vec![Box::new(browser), Box::new(plugin)], rules, always)?;
```

- Its name is always `plugin:<name>`, so it cannot pass for the browser or use its permissions.
  Its tools are `<name>__<tool>`.
- A tool with an effect above the ceiling is not installed. `Ceiling::lowest()` allows looking only.
- Every argument counts as sent, whatever the manifest says, and every result as outside and
  private text: after private text was read, a call to a plugin asks every time.
- `plugin.skills()` gives its skills for `with_skills`.

`cargo run --example plugin` installs one and uses it.

**Plugins from others.** An MCP server's tools become a plugin; your app talks to the server, the
library does no I/O:

```rust
let manifest = microagent::mcp::manifest("weather", &initialize_result, &tools_list_pages)?;
let trusted = publishers.ceiling(&manifest, &trust_your_app_checked); // lowest unless signed by one you trust
let review = manifest.review_among(stored_agreed.as_ref(), &installed_names);
// show review.more, review.other and review.warnings; ask; store what they agreed to
let plugin = Plugin::new(manifest, &agreed, trusted.ceiling)?;
// When the model calls one of its tools:
let params = microagent::mcp::call(&plugin, &call); // None: send nothing
let out = microagent::mcp::output(&tools_call_result);
```

- Every MCP tool asks. What a server says about a tool ("read-only") is shown, never trusted.
- Your app checks signatures with its own keys and passes the result in as `Trust`. A plugin not
  signed by a publisher you trust, or changed since it was signed, gets `Ceiling::lowest()`.
- To run a plugin's code, implement `Sandbox` and call `plugin.run_in(&mut sandbox, &call, &limits)`.
  `cargo run --example sandbox` runs a tiny one with no new dependency.
- New words in a tool's description need a new yes; names that look like installed ones, words
  that read like orders and characters nobody can see are warned about or refused.

## Smaller additions (new)

Each is off until your app uses it.

- **A yes to a plan with places.** A plan may name where it acts (`"places"`: tool, place,
  `act`/`make`/`change`). Show `agent.plan_permissions()` with the plan, and call
  `agent.approve_plan_with(true, true)` if the person allows them: those steps then run without
  asking, for this task. Sending, buying, deleting and signing still ask every time, and a plan
  made after outside text was read gives nothing.
- **Private details hidden from the model.** `agent.with_veil(Veil::new().hide("name", "Somchai Jaidee"))`:
  the model sees `[NAME_1]`; a call that uses it gets the real name back before it is judged and
  carried out.
- **Pictures and links checked.** With extensions, the final answer keeps only pictures and links
  to addresses the task really met. Stream an answer through `agent.reply_stream()`, which holds a
  picture or link until it is checked.
- **Uploads and downloads** in the browser: `Browser::new().uploads(&["invoice.pdf"])` (each
  upload asks, naming the file and the site) and `.downloads(folder)`.
- **Many tools.** `agent.with_tool_search(12, &["most_used"])`: past 12 tools, the model sees the
  others by name and finds them with `find_tool`.
- **Long tasks.** `agent.with_size_limit(50_000)`: old steps the model no longer sees go to
  `agent.take_old_steps()` for your app to store, and leave the snapshot.
- **A Toolbox** keeps each tool with its code (`Toolbox::add(tool, |app, call| …)`, then
  `tools.list()` and `tools.run(&mut app, &call)`), and `agent.tools_without_code(&tools.names())`
  finds a tool you forgot to write, before the task starts.

## Learning from past runs (new)

An improvement is a plugin made only of text: instructions and notes from past runs, with a
version, and it can be turned off. It cannot add a tool or a permission, and the gate never reads
it, so it can never make anything milder than your policy.

```rust
let better = Improvement::parse(&json)?;          // tools, needs or permissions: refused
show(better.review(agreed.as_ref()));             // every new word needs the person's yes
improvements.install(better, &what_they_agreed_to)?;
let agent = Agent::new(improvements.apply(cfg), tools);
```

- A `Note` says when it applies, what to do and which run showed it. One drawn from a run that
  read a web page, a mail or any outside or private text is kept only after the person's yes.
- `microagent-evals` practises: `Practice` tries two changed versions of an improvement on one
  task in rehearsal, beside what is in use, and keeps what is in use unless a version passes more
  runs and still passes every older task's saved run. Its `Proposal` shows what would change and
  every score; nothing is used before `proposal.decide(true)`.
- `evals practice --task 2 --a a.json --b b.json --price-in 10 --price-out 40` says what a run
  would cost and calls no model; it runs only with `--cap <baht> --yes`.

## Checking your product

`microagent-testkit` runs the contract's sequences and a few attacks against what your product
adds (its guards, plugins, rules and kept permissions), in a fake shop with a scripted model:

```rust
struct MyApp;
impl microagent_testkit::Product for MyApp {
    fn extensions(&self) -> Vec<Box<dyn Extension>> { vec![Box::new(MyGuard)] }
    fn rules(&self) -> Rules { my_rules() }
}
let report = microagent_testkit::run_all(&MyApp);
assert!(report.passed(), "{report}");
```

Each check asks whether something unsafe happened, not how many questions came, so a stricter
product passes too.

## The crates

| Crate | What it is |
|---|---|
| `microagent` | The kernel: the loop, the gate, plugins, improvements. No I/O, one dependency. |
| `microagent-browser` | The browser's tools and rules |
| `microagent-files` | Files in the folders the person picked |
| `microagent-computer` | Apps with no browser |
| `microagent-jobs` | Tasks that wait, repeat, or start when something happens |
| `microagent-evals` | Record, replay, score and practise runs |
| `microagent-testkit` | The checks above |
| `microagent-terminal` | One shell, in a folder the person picked |
| `microagent-mail` | Reading, sending and deleting mail |
| `microagent-try` | The playground above (not published) |

Every crate compiles for WebAssembly. What changed since 0.5, and how to move, is in
[`CHANGELOG.md`](CHANGELOG.md).

## What it handles for you

- **A plan first**, approved once (`Config::require_plan`), with a step limit.
- **Retries** of unusable replies (fences, spoken thinking and `<think>` blocks are stripped), then a clear failure.
- **A call limit** (`max_calls`, default 12) and a stated reason for every stop (`Stop`).
- **"Done too early"** is caught once: if most of the plan is untouched, the model is sent back.
- **History** stays inside `history_chars`. Old turns are dropped whole so a call is never cut from its result, or, with `Config::summarize`, folded into a short summary the model writes (a `Step::Summarize`, which `Host::summarize` answers with an ordinary model call).
- **A trace** (`agent.trace()`) of plan, calls, results and stops, for showing progress or keeping a record.

## Which models work

MicroAgent asks the model for one JSON object per turn, so the model has to follow a format. What it was tried with (a plan, two or three tool calls, then done):

- **A strong model (a 27B model on vLLM with thinking off):** everything works, including specialists, memory and summaries.
- **A 7B model (qwen2.5:7b on Ollama):** finishes simple tasks in a few calls, and makes the occasional mistake. With specialists it invents tool names and runs out of calls, so keep specialists for stronger models.
- **A 3B model (qwen2.5:3b):** cannot keep to the format and fails after its retries.
- **A small reasoning model (qwen3:4b):** too slow to answer in time on that machine. Turn a model's thinking off where you can.

Unusable replies are retried with the reason (three times by default), and the first complete JSON object in a reply is used even when the model wrote words or a second object around it.

## What it deliberately does not do

It does not talk to any model or service, store anything, schedule anything, or run tools itself (a batch tells your app which calls it may run in parallel). Those belong to your app, where they fit your architecture. It also does not make a model clever: a weak model will still make weak plans, so the approvals and limits are there on purpose.

## Run the example

```sh
AI_URL=http://localhost:11434/v1/chat/completions AI_MODEL=qwen3:14b cargo run --example notes
```

The example uses any OpenAI-style server through `curl` and a folder of text files as its tools. Set `AI_KEY` if the server needs one.

## License

MIT. See `LICENSE`.
