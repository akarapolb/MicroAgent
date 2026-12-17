# Center's background runner for jobs: a design note

Status: proposal. Not built. It is a change to Center, so it needs the owner's yes before work starts. It follows [contract.md](contract.md), section 15, decision 6: when Center is closed, jobs run in a Windows background task; the library stays host-neutral.

## What is where

| Part | Does |
|---|---|
| `microagent-jobs` (built, Part 11) | The form of a job, the check (due, allowed, already running), holds for the person, waits, loops, daily limits, missed runs. No I/O, no clock. |
| Center, the app | Makes, shows and removes jobs with the person. Shows held asks and waiting tasks, and takes the answers. Registers the runner with Windows. |
| `center-jobs.exe`, the runner (new) | Started by Windows Task Scheduler. Checks every job, runs those that are due, holds what needs the person, and exits. Shares Center's code for the model, the drivers and the store. |

## Files

All under Center's data folder, written as a whole and renamed into place, so a crash never leaves half a file.

| File | Holds |
|---|---|
| `jobs/<id>.json` | `Job::to_json` |
| `jobs/book.json` | `Book::to_json` |
| `jobs/held/<id>.json` | `Held::to_json`: the ask in words, the snapshot, its revision |
| `jobs/waiting/<n>.json` | `Waiting::to_json`: a task put away by `wait` |
| `jobs/events.json` | Events seen and not yet checked, oldest first |
| `jobs/log/<day>.jsonl` | One line per check and per step of a run, for the person to read |

One lock file, `jobs/lock`, taken with an exclusive open (`CreateFile` with no sharing). The app and the runner both take it before changing anything under `jobs/`. Whoever holds it does the work; the other waits up to 10 seconds, then leaves it for the next time. This is how a job never starts twice: `Book::begin` claims the run, and the lock makes that one step across processes.

## Registration

Center registers one task with Task Scheduler when the person makes their first job, and removes it when the last one goes:

- Runs `center-jobs.exe --check` as the signed-in person, only when they are signed in ("Run only when user is logged on"), never with saved credentials and never elevated.
- Every 15 minutes, and at sign-in. "Run task as soon as possible after a scheduled start is missed" is on; the library decides whether a missed time is skipped or run once.
- Stops the run after 30 minutes. Does not start a new instance if one is running.
- Wakes the computer: off. A job is not a reason to wake a laptop.

## One check, by the runner

1. Take the lock. Read the jobs, the book and the events.
2. For a folder job: list each watched folder and compare it with the listing kept from last time. Each new file becomes `Event::arrived`. A watcher can miss a file while nothing runs, so the listing, not a live watcher, is the record.
3. For each waiting task: `Waiting::wake(now, event)`. If it wakes, open the snapshot with `Agent::open` and `Reopen::latest(revision)`, answer the `Check` with the result, and drive it as below.
4. For each job and each event: `Book::begin`. On `Skip`, call `Book::skip`. On any `Wait`, log the reason. On `Stuck`, open the run's last snapshot: a call under way comes back as `Check`, which the driver answers with what it finds, never by running it again; then `Book::end`.
5. A run: `Job::agent` with Center's drivers, `agent.begin(job.input(event))`, then a loop:
   - `Book::note` sees every step before it is carried out.
   - `nobody_there(step)` returns `Some`: write `Held::new`, call `Book::hold`, show a Windows notification ("A job needs you: …", no details of what was read), and stop the run.
   - Otherwise answer as Center does today: the model, facts, a `Run` (save the snapshot first, as the contract requires), `Check`.
   - `Done`: `Book::end`, log the summary.
6. Write the book, release the lock, exit.

## Held asks and the person

- Center shows held asks in a list, with the ask in full, as `Held::ask` gives it.
- Yes or no: open the snapshot with `Reopen::latest(held.revision)` and the job's permissions, take the step from `resume()`, answer it, and carry on in the app, with the person there. Then `Book::answered`, and `Book::end` when it is done.
- `Held::lapsed`: open, `stop()`, `Book::end`, and tell the person it was not done.
- Nothing is answered for the person. The runner has no way to say yes.

## Limits it keeps

- Each job: an end date, `per_day`, `calls`, and only its own permissions. Never a send, a purchase, a delete, an overwrite or a signature without the person.
- The runner, proposed: a monthly cost limit for jobs, like the eval's (section 15, decision 5). A run that would pass it is held with the ask "Over the month's limit". The owner sets the figure.
- No pictures are kept; snapshots are written without them.

## Left open

- Mail as an event needs a mail driver in Center; only files are in Part 11's tests.
- Whether a job may run while Center is open, or Center does the checking itself then. The lock allows either; the simple choice is that the runner always does it.
- How a job is made: a form in Center, or a sentence the model turns into the JSON for the person to check. Either way the person sees every part before it is saved.
