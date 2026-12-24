# Changes

## 1.0.0 (2026-12-25)

### Late changes

- **Look-alike words no longer slip past the gate.** A label is read as plain words before the gate
  judges it: Cyrillic and Greek letters that look Latin, invisible characters and full-width letters
  become the ordinary letters, and a word spelled out letter by letter ("p a y", "p.a.y") is
  joined. "Рау now" now asks every time, as "Pay now" does, in the browser and in computer use
  (`microagent_browser::plain`). Thai is left as it is.
- **Edge-case tests** (39): broken, empty or hostile replies from the model, the gate's words in
  English and Thai, addresses that are not the public web, odd or missing page facts, password
  managers and blocked apps in every spelling, damaged and cut-short snapshots, plugin manifests
  and ceilings, and private details hidden in every case and spelling.

### The playground (not published)

- **A playground:** `cargo run -p microagent-try` runs eight short scenarios offline, asking you
  at every approval; `--auto` runs them for CI and approves nothing. Not published.
- **The playground in a browser:** `crates/microagent-try/web` runs the same scenarios as a static
  page through `step_json` / `apply_json`, compiled to WebAssembly. Offline only. Not published.
- **Real behaviour in the playground:** `--folder PATH` runs the files scenario on a throwaway
  copy of a real folder (with `--model`), and `--serve` serves the page from 127.0.0.1 with the
  agent and the model in that process, so a real model can be tried in the browser while the key
  stays out of the page.
- **A chat in the playground:** with `--serve --model`, the page's Chat tab takes your own tasks,
  one message after another, in a world you pick (the fake shop, notes, terminal or plugin, or a
  copy of your folder), with the plan, each tool call and each approval in the thread, and the
  wire beside it. Light and dark, and narrow screens.
- **Stop and Retry in the chat:** the agent works one step at a time, and Stop (or Esc) ends the
  message after the step under way; a call it was waiting to make is told it never ran. Retry
  sends the last message again, to the same agent.
- **What each chat reply cost, and Export:** every reply shows what its model calls spent, and
  Export downloads the conversation as JSON, with the wire of every message.
- **`--max-tokens` for the playground:** more output tokens a reply for a model that reasons
  before it answers (800 by default, as before). An empty reply that used every token now ends
  the message with a note saying so, instead of being sent back again and again.
- **`--timeout` for the playground:** how many seconds one model call may take (120 by default,
  as before). A call that runs out says so and names `--timeout`, instead of curl's own error.
- **The chat shows the answer as it arrives:** a chat's model calls stream, and the page shows the
  final answer while the model writes it, or how much it has written of a plan or a call. Stop
  ends a streaming call at once and counts the most it could have cost. A model that cannot
  stream still answers, all at once.
- **The chat's shop needs a card:** "Place order" fails until the card number is filled in, and
  only the person can fill it in (the agent's typing there is handed over), so a real model meets
  the hand-over. The world line says whether you filled it in.

### The 1.0 kernel, plugins and the safety review

- **Memory, skills and specialists are extensions** inside the kernel (`src/builtin.rs`). The old
  ways in (`with_memory`, `with_skills`, `with_specialists`, `Recipe`, `Specialist`) are unchanged,
  and so are their snapshot fields. Giving skills or memory again after a restore keeps the skills
  loaded and the notes kept.
- **The extension contract is stable.** `Sends`, `Origin`, `Verdict` and `Marks` become
  `non_exhaustive`; match `Sends` and `Origin` with a careful `_` arm (`NotKnown`, `Unknown`).
- **A host tool can say it deletes or signs:** `Risk::Delete` and `Risk::Sign` (review K1(c)).
  They always ask, whatever the `Policy` says; with extensions they are the effects delete and
  sign, so they ask every time; the built-in runner declines them unless you approve them.
  `Risk` is now `non_exhaustive`, so a `match` on it needs a last arm.
- **Permissions over JSON:** `Agent::grants_json` lists the permissions held and
  `Agent::revoke_json` takes one back, so a host in another language need not make a new agent
  to take one back (review K13). Neither is a step, and `WIRE` stays 1.
- **The safety review (part 17.3)** is answered: each finding agreed with is fixed in its own
  commit with a test, and those left as they are are explained in `docs/promises.md` section 5.
  Everything only gets stricter:
  - **Kernel.** With extensions, a host tool that sends or spends asks every time whatever the
    policy. `revoke` reaches a specialist at work. `Agent::open` never runs a host call twice, and
    without the seal never runs one at all. The reply check also covers questions and plans and
    has no known way round. A yes for an unclear call covers that tool only (`Grant::tool`). An
    extension keeps its installed name. Sites are read as a browser reads them. The veil ignores
    case and keeps placeholders whole. Pictures in a driver's facts are left out of snapshots.
  - **Plugins, improvements and jobs.** A plugin's arguments always count as sent. An
    improvement's version is only a number. A plugin's skills are labelled and count as outside
    text. A job's `may` refuses `unclear`, and `nobody_there` holds steps it does not know.
  - **Browser.** Enter in a box with no form sends. A button whose words say nothing is Unclear,
    not a plain act, and more words are known. A risky click names its page and row. Code and card
    boxes are found by more than exact words and by what is typed. A banner button's words count.
  - **Computer.** A line break cannot be typed; Enter in a box sends in a messenger and is Unclear
    elsewhere. Terminals are view only. A dialog's button is judged by the dialog's words. The app
    must come from the driver. Send keys, deleting a mail by key, more program files, more words
    and formulas that fetch an address are judged by what they do.
  - **Terminal.** sed, awk, sort and tar options that run code or write, bash `>&file`, setting
    aliases, variables and defaults, PowerShell's curly quotes and long dashes, `New-Item -f` and
    git's case and shortened options, wildcards and variables for secret files, paths through
    variables, parameters and drives, here-documents, long lines and more lasting changes.
  - **Mail and files.** An attachment is checked as it really is, through the driver. The trash
    is found by its use and its last name. Writing a file a program runs by itself asks every time.
- **What 1.0 promises** is written in [`docs/promises.md`](docs/promises.md): the code API, snapshots,
  the JSON wire format and manifests, each with a test in `tests/promises.rs` that reads files 0.6.0
  wrote (`tests/promises/`).

## 0.6.0 (ready, not released)

Browser use and plugins, natively, without the library doing any I/O. The design is in
[`docs/contract.md`](docs/contract.md).

### The kernel, `microagent` 0.6.0

- **Extensions and the gate.** An `Extension` says what each of its calls would do (`Judgement`:
  effects, place, facts, what it sends); a fixed gate in the library decides. Effects are look,
  act, make, change, send, buy, delete, overwrite, sign, secret and unclear. Levels go from
  `Free` to `Ask`, `EveryTime`, `HandOver` and `Refuse`, and the strictest rule wins. Buying,
  sending, deleting, overwriting and signing ask every time; only the person types into a password,
  card or bank field. Guards can only make a verdict stricter.
- **New steps:** `Step::Inspect` (look at the thing now), `Step::Approve` (ask the person),
  `Step::HandOver` (let the person do it) and `Step::Check` (after a restore, find out what became
  of a call). Each has its own number, so an old or repeated answer is refused.
- **Marks and the data rule.** Results say whether they are from outside and private
  (`ToolOutput::marked`). After private text was read, anything that carries text out asks every
  time (`Rules::after_private`); typing on a place asks once, and a yes for the task covers that
  place (`Rules::typing`, never looser than `Ask`). An address the person never gave counts as
  sending.
- **Permissions:** once, for the task (one extension, one exact place, one kind of effect), and
  always (acting only), which the host stores and passes back. `revoke` takes one back.
- **Plugins.** A `Manifest` (JSON) describes a plugin's tools, their effects and places, its
  skills and what it needs. A `Plugin` is an extension named `plugin:<name>`, so it cannot pass
  for the browser or use its permissions. The host sets a `Ceiling` of effects it allows.
  `Manifest::review` lists what the person agrees to at install and what an update adds;
  `Plugin::new` refuses a manifest that asks for more than the one agreed to. Every argument to a
  plugin counts as sent, and its results as outside and private.
- **Plugins from others** (build part 12). `mcp::manifest` turns an MCP server's `initialize` and
  `tools/list` pages into a `Manifest`; `mcp::call` and `mcp::output` carry a judged call to
  `tools/call` and its answer back, with no I/O in the library. Every MCP tool's effect is
  unclear, so it asks; a "read-only" hint is shown (`PluginTool::said`) but never trusted, and only
  a stricter hint (destructive) is taken. Trust is checked by the host: it passes a `Trust`, and
  `Publishers` gives a known publisher's ceiling only when its signature covers this very
  manifest (`Manifest::signed_text`); anything else stays at `Ceiling::lowest()`. `Sandbox` is a
  trait the host implements to run a plugin's code within `Limits`; `Plugin::run_in` runs only a
  call the kernel judged as that plugin's. A plugin's answer is now outside and private however
  it was marked. A tool's new words, or new code under the same name, need a new yes;
  `Manifest::review_among` warns about names that copy or look like installed ones and words that
  read like orders (`Review::warnings`); characters nobody can see refuse the manifest.
- **Several agents side by side** (off unless the host gives `Agent::with_team(Team)`).
  `Agent::ready()` lists every step that is ready, and each answer finds its agent by its number.
  The first agent to change a place claims it; the person sees one ask at a time, naming its
  agent; stop ends them all. With `Team::helpers()` the model gets a `helper` tool; a helper gets
  only tools the lead may use itself. `Team::most` caps how many agents a task starts (8), and the
  task's token and money limits cover them all. `helper` is now a reserved tool name, like
  `delegate`. A specialist that finishes no longer ends the task's "for this task" permissions.
- **Saving:** snapshots are written as version 2 (version 1 is still read). `Agent::open` with
  `Reopen` brings back a task with extensions; a call that was handed to the host comes back as
  `Check`, never as a second `Run`. An unsealed snapshot loses its permissions.
- **The model layer.** `Protocol` (`TextProtocol`, `NativeProtocol` for a provider's own tool
  calls) and `History` (`Window`, `Chunks`) can be swapped. `Agent::model_failed` shrinks the
  history and retries once when the context is too long. `Config::cost_limit` with `Price` stops
  a task near the limit the host allows; it can go over by up to two requests, so keep a margin. Spans (`Agent::spans`) trace each request
  and call, without secrets.
- **Other languages:** `Agent::step_json` and `Agent::apply_json` carry every step and answer as
  JSON (`WIRE` is its version).
- **Smaller additions** (build part 10), each off until the host uses it:
  - *A yes to a plan with places.* A plan may name, beside its steps, the tool, place and actions
    it needs (`"places"`). `Agent::plan_permissions` shows what a yes would give, and
    `Agent::approve_plan_with(yes, true)` gives each as a "for this task" permission: acting,
    making and changing only, never for a plugin, and none for a plan made after outside text was
    read. The plain `approve_plan` gives none. In JSON, `plan` carries `permissions`, and
    `approve_plan` takes `permissions: true`.
  - *Checks on requests.* `Veil` names private details and `Agent::with_veil` hides them from
    the model behind placeholders such as `[NAME_1]`, always the same, and puts them back into a
    call before it is judged, so a placeholder never reaches a page. A placeholder that stands for
    nothing given sends the call back.
  - *Checks on replies.* With extensions, the final answer keeps only pictures and links to
    addresses the task met; `Agent::reply_stream` (`CheckedStream`) holds a picture or link while
    it streams in until it is checked, and `Agent::reply_check` (`ReplyCheck`) checks anything
    else the app shows.
  - *Finding tools.* `Agent::with_tool_search(after, pinned)`: past `after` tools, the others are
    listed by name and found with `find_tool` (`FIND_TOOL`, now a reserved name).
  - *A size limit.* `Agent::with_size_limit(chars)` hands the oldest steps the model no longer sees
    to the host (`Agent::take_old_steps`), so the saved task stops growing.
  - *The Toolbox.* `Toolbox` keeps each of the host's tools with its code;
    `Agent::tools_without_code` finds a tool with no code at the start.
- **Learning from past runs** (build part 16). An `Improvement` is a plugin made only of text:
  instructions and `Note`s, with a name and a version, and it can be turned off. A manifest that
  names tools, skills, needs, permissions, places, rules or anything unknown is refused. Its words
  reach the model only through `Config::instructions` (`Improvements::apply`), which the gate never
  reads, so it cannot loosen anything. A `Note` says when it applies, what to do and which run
  showed it; one drawn from a run that read outside or private text is not kept by the `Notebook`
  without the person's yes (`Note::agreed`). `Improvements::install` takes the version the person
  agreed to and refuses new words; `Improvement::review` shows them.

### New crates, each 0.1.0

- `microagent-browser`: the browser's tools and rules, judged from what the page shows. Uploads
  (`Browser::uploads`, asked every time with the file and the site) and downloads
  (`Browser::downloads`) are off unless the host turns them on.
- `microagent-files`: work in the folders the person picked; overwrite and delete ask every time.
- `microagent-computer`: apps with no browser, judged from their own controls where they can be read.
- `microagent-jobs`: tasks that wait, repeat, or start when something happens, always with an end date.
- `microagent-evals`: record, replay, rehearse and score runs, within a cost limit. `Practice`
  (part 16) tries two changed versions of an improvement on one task in rehearsal beside the setup
  in use, takes one only when it passes more runs, refuses one that breaks an older task's saved
  run (`baseline/recordings`), and gives a `Proposal` the person decides on. `evals practice`
  needs `--cap` and `--yes` to call a model, and keeps the ledger.
- `microagent-testkit`: the contract's sequences and attacks, for a product to run on itself.
- `microagent-terminal`: one shell in a picked folder; every command in a line is judged, hidden
  ones included, and only commands that just look run without asking.
- `microagent-mail`: reading counts as outside and private; sending, replying, forwarding and
  deleting ask every time and show every recipient and file.

### Moving from 0.5

Without extensions, almost nothing changes:

- A `match` on `Step` needs a last arm: `_ => agent.unsupported()`. It answers any step your host
  does not know carefully: no facts, no, not done.
- Make a `ToolCall` with `ToolCall::new`, since the type can now grow.
- The built-in runner (`run`) without `approve_call` now declines a call that moves money, and any
  ask that a guard or the data rule raised. In 0.5 it said yes to everything.
- `Host` has new methods for the new steps, each with a careful default.
- Snapshots are written as version 2. Going back to 0.5 loses open tasks.
- Two tools with one name: the first is used, as before, and the trace notes it.

To use the browser, files or plugins, install extensions with `Agent::with_extensions`, answer the
new steps, and save with `snapshot()` before you carry out an extension's call. Run
`microagent_testkit::run_all` on your product in its tests.
