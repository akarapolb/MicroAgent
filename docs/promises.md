# What 1.0 promises

MicroAgent 1.0 keeps four things for every 1.x version: the code API, saved tasks (snapshots), the
JSON wire format, and the files a host stores (manifests and the like). Each promise below has a test
in [`tests/promises.rs`](../tests/promises.rs), and the files it reads are in
[`tests/promises/`](../tests/promises). Those files were written by 0.6.0 and are never edited: a
later version adds its own beside them.

Above the four sits the one that matters most to the person: **the gate only gets stricter.** No 1.x
version makes a call that asked before run without asking. A yes before anything that sends, buys,
deletes or signs; never typing into a password, card or bank field; every action can be logged by the
host; pictures never stored by the library; a plugin or improvement never loosening the host's
policy. A later version may ask more often. It never asks less.

This applies to the kernel, `microagent`. The other crates (browser, files, computer, jobs, evals,
testkit, terminal, mail) stay 0.x and follow the usual rule for that: a middle number may break.

## 1. The code API

| Promise | Test |
|---|---|
| No public name is removed or renamed, and no public function changes its arguments or result, before 2.0. | `the_code_api_keeps_its_ways_in` names every public item and the shape of the main methods |
| The old ways in stay: `with_memory`, `with_skills`, `with_specialists`, `start_child`, `Recipe`, `Specialist`, `remember`, `use_skill`, `delegate`. Memory, skills and specialists are extensions inside the kernel now (build part 17.1), and that changes nothing for a host. | the same test, and every test from before part 17, unchanged |
| The names of the agent's own tools stay: `delegate`, `helper`, `remember`, `use_skill`, `ask_user`, `find_tool`. A host may not use them. | the same test |
| A trait (`Extension`, `Host`, `Protocol`, `History`, `Sandbox`) gains a method only with a default, and the default is the careful answer: no tools, no text, unclear, free for a guard, nothing saved. An extension that gives only its name keeps compiling. | `an_extension_needs_only_its_name` |
| `Agent` stays `Send` and `Sync`. | `the_code_api_keeps_its_ways_in` |

What a minor version (1.1, 1.2) may still add, so write code that allows it:

- New public items, new methods, new constructors.
- A new variant of a `non_exhaustive` enum: `Step`, `Effect`, `Answer`, `Sends`, `Origin`,
  `AgentError` and the others marked so. Match them with a `_` arm that does the careful thing: an
  unknown `Effect` is `Unclear`, an unknown `Sends` is `NotKnown`, an unknown `Origin` is `Unknown`.
- A new field in a `non_exhaustive` struct. Make them with their constructors.
- A new field in `Config`. `Config` is not `non_exhaustive`, so that `..Config::default()` keeps
  working: always write it that way.

Kept closed, so they never gain a variant: `Level` (its order is a safety rule), `Private` and `Ended`.

Not promised: the words the kernel writes for the model (instructions, prompts, messages after a
call), the wording of trace lines and errors, and the minimum Rust version, which may rise in a minor
version.

## 2. Saved tasks (snapshots)

| Promise | Test |
|---|---|
| Every snapshot a released version wrote opens in every later 1.x version: version 1 (0.5) with `restore`, version 2 (0.6) with `restore` (no extensions) or `open`. | `a_version_1_snapshot_still_restores`, `a_version_2_snapshot_without_extensions_still_restores` |
| A task opened from a snapshot carries on where it was: a call that waited comes back, notes and loaded skills stay. | the same tests |
| A call that waited for the person's yes still waits after opening; a call handed to the host comes back as `Check`, never as a second `Run`. | `a_version_2_snapshot_with_extensions_still_opens_and_never_buys_without_a_yes` (and `tests/saving.rs`) |
| A snapshot that needs more than this version has (its `needs`) is refused, not half read. `restore` still refuses one that needs extensions. | the same test, and `a_damaged_or_newer_snapshot_is_refused` |
| Pictures from extensions are never in a snapshot, and an unsealed snapshot loses its permissions. | `crates/microagent-computer/tests/tools.rs` (a picture's data is never in a snapshot), `an_unsealed_snapshot_loses_its_permissions_and_its_plan` in `tests/saving.rs` |

A later version may write a new snapshot version, with new fields. It keeps reading the old ones, and
a test file is kept for each.

## 3. The JSON wire format

| Promise | Test |
|---|---|
| `WIRE` is 1 for all of 1.x. | `wire_is_unchanged` |
| Every message 0.6.0 sent for a step is still sent, with the same fields and values: the purchase in `tests/promises/wire-0.6.0.jsonl`, answer by answer, including an approval, a hand-over and an error. Only the words for the model (`system`, `prompt`, `messages`, `tools`) may change, and they stay there with the same type. | `wire_is_unchanged` |
| Every answer 0.6.0 took is still taken, and the error codes (`wrong_step`, `wrong_call`, `not_offered`, `duplicate_tool`, `duplicate_extension`, `missing_extension`, `old_snapshot`, `bad_snapshot`, `extension`, `bad_answer`) stay. | `wire_is_unchanged` replays the answers; `tests/wire.rs` |

A message may gain fields within `WIRE` 1, so a host ignores fields it does not know. A new kind of
step may come, as `Step` may gain one: a host that does not know a `step` stops and shows it to the
person. Changing or removing a field makes a new `WIRE` number, which is 2.0.

## 4. Manifests and the other files a host stores

| Promise | Test |
|---|---|
| A plugin manifest 0.6.0 read is still read, and its `signed_text` is byte for byte the same, so a publisher's signature made today still covers it. | `a_plugin_manifest_still_reads_and_its_signed_text_is_unchanged` |
| An MCP server's `initialize` and `tools/list` pages still become the same manifest: every tool unclear, a read-only hint shown but not trusted, a destructive hint taken. | `an_mcp_server_still_becomes_the_same_manifest` |
| An improvement and a notebook of notes still read, and write back the same. | `an_improvement_and_a_notebook_still_read` |
| A recipe and a `SKILL.md` file still read. | `a_recipe_and_a_skill_still_read` |

A manifest may gain fields in a minor version. An effect name this version does not know reads as
`unclear`, so it asks. A manifest that asks for more than the one the person agreed to still needs a
new yes.

## 5. Findings from the safety review left as they are

The safety review of build part 17.3 found 23 must-fix findings, 18 should-fix findings and 10
notes. Every finding that was agreed with is fixed in its own commit, with a test named after it
(`tests/review17.rs` in the kernel and in the browser, computer, terminal, mail and files crates).
What is left, in whole or in part, and why, is listed here.

### Left as they are, by design

| Finding | What stays | Why |
|---|---|---|
| K1, part | A host tool's `Risk` has no kind for deleting or signing, and a `Read` tool that `sends_out` is judged by the data rule, not by the fixed floor | `Risk` is part of the code API: a new kind would be a new promise. A host tool that deletes or signs belongs in an extension, whose judgement can say so. A search that carries words out asks every time after private text was read, which is the data rule's job. |
| K3, part | `Agent::restore`, the old way back in, still gives a host call in progress back as a second `Step::Run` | It is the 0.5 promise for hosts without extensions. `Agent::open` gives `Step::Check`, and does so even for a read when the snapshot is not sealed (K6). |
| P1, part | A manifest may still name a web origin as a tool's place | The ledger example and the fixtures do. A plugin's arguments always count as sent (P1's fix), so the place no longer lets private text through without a yes. |
| P4 | `Notebook::from_json` reads `from` and `agreed` from the JSON it is given | The notebook is the host's own record. The host must build notes drawn from a run with `Note::from_run`, never from text a model or a page wrote. The contract says this. |
| P6 | "A job's own writes never start a job" covers only what the host reports to `Book` | The jobs crate does no I/O: it knows a write only when the host tells it, and the files extension is the one that reports its paths. A host that runs other writing tools in a job must report their paths too, or rely on the daily limit, which stops a loop. The contract now says so. |
| C3, part | `computer_open_app` takes the app's name from the model | Nothing is open yet, so there is no driver fact to take it from. The guard still refuses password managers, blocked apps and view-only apps by that name. |
| T8, part | `git checkout name` with one plain name (no dot, slash or wildcard) is a change, not an overwrite | It is how a branch is switched. A file with no dot in its name (`Makefile`) checked out this way is judged a change; `git checkout -- Makefile` and `git restore` are overwrites. |
| T9, part | Programs that only list or count (`ls`, `dir`, `tree`, `du`, `wc`, `stat`, `Get-ChildItem`) are not asked about for a wildcard or a variable | They never show what is in a file. A wildcard in any other command is matched against names of secret files. |
| K9, part | International host names are shown as written, not in punycode | Matching stays exact, so no permission is used for another site. Showing punycode needs IDNA tables the kernel does not carry. |
| K10, part | The veil finds a detail only as given, in any case: `123456789` is not found when `123-4-56789` was given | The veil covers text, as documented. A host that needs more gives each form it knows. |
| K11 | Every address in a host tool's result counts as given by the person | A host marks a tool's result with addresses only for a search. The contract says that a host must not fill `addresses` for a tool that reads pages. |
| K12 | Without extensions, `remember` keeps a note with no yes | This is the 0.5 promise for hosts without extensions. With any extension installed, a note after outside text asks. |
| K13 | The JSON wire has no command to list or take back a permission | It can be added later without breaking the wire, as a new `do`. Until then a host in another language stores the permissions it gave and makes a new agent without one it takes back. |
| P8 | The first install review does not list argument names; `warn_words` reads descriptions only | Words in argument names reach the model only as names, and every argument counts as sent. The review lists what the model reads as instructions. |
| P9 | MCP's `openWorldHint` is only shown; there is no limit on how many improvements are installed | An MCP tool is always Unclear and its arguments always count as sent, so the hint could not make it stricter. Each improvement needs the person's yes and has its own size limit. |
| B6, part | The browser's `Address:` line, `tab:true` and a `<select>` that sends when changed depend on the driver | The library cannot see them. A picture a driver puts in its facts is now left out of the snapshot (B6's fix). |
| F3 | `files_search` splits a line at its first `:` | The driver writes the lines; a folder whose name has `:` in it is rare. The driver can send each found line as JSON to remove it. |
| F4 | A draft is a make; a file can change between the yes and the send; hard links and 8.3 short names | A draft sends nothing to anyone, though it is kept on the mail server. The size and fingerprint of an attachment are shown with the yes (F1), so a driver can refuse a file that changed. Hard links and short names need the driver's real path, which the mail and files extensions now ask for. |

