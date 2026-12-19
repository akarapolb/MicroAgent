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

The safety review of build part 17.3 is written in the shared notes. Every finding that was agreed
with is fixed in its own commit, with a test. Those left as they are, and why, are listed here.

(None yet: the review had not finished when this was written.)
