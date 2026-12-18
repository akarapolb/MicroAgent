//! Step 15.1: known read-only commands run; every other one asks; a delete, an overwrite or a send
//! asks every time, whatever the person said before.

mod fake;

use fake::{facts, judged, level, posix, ps, run, run_in, script, FakeTerminal};
use microagent::{Answer, Effect, Level};

#[test]
fn commands_that_only_look_run_at_once() {
    let t = posix();
    for c in [
        "ls -la",
        "cat README.md",
        "grep -rn TODO src",
        "git status",
        "git log --oneline -5",
        "git diff HEAD~1 -- src",
        "git branch -a",
        "find . -name '*.rs' -type f",
        "wc -l src/*.rs",
        "head -20 a.txt | sort | uniq -c",
        "sed -n 1,20p a.txt",
        "echo hello",
        "ls 2>/dev/null",
        "cat a.txt 2>&1 | grep x",
        "pwd",
        "jq .name package.json",
        "LANG=C ls",
        "if test -f a.txt; then cat a.txt; fi",
        "for f in *.txt; do wc -l \"$f\"; done",
        "cargo --version",
        "ls # and then rm -rf everything",
        "cd src && ls",
    ] {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::Free, "{c}: {:?} {:?}", j.verdict, facts(&j));
        assert_eq!(j.judgement.effects, vec![Effect::Look], "{c}");
    }
    let t = ps();
    for c in [
        "Get-ChildItem -Recurse",
        "Get-Content a.txt | Select-String foo",
        "git status",
        "ls | Where-Object { $_.Length -gt 100 } | Sort-Object Length",
        "Get-Content a.txt | Measure-Object -Line",
        "$PSVersionTable",
        "Test-Path a.txt",
        "dir src",
        "cat a.txt",
        "Get-ChildItem | Select-Object Name, @{n='KB'; e={ $_.Length / 1KB }}",
        "Get-Date -Format yyyy-MM-dd",
        "Get-ChildItem 2> $null",
    ] {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::Free, "{c}: {:?} {:?}", j.verdict, facts(&j));
    }
}

#[test]
fn looking_outside_the_picked_folders_asks() {
    let t = posix();
    for c in ["cat /etc/passwd", "ls ~", "cat ~/.bashrc", "ls ../..", "cd / && ls", "grep -r x /home/dana/other"] {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::Ask, "{c}: {:?}", j.verdict);
        assert!(facts(&j).iter().any(|f| f.starts_with("Outside the picked folders")), "{c}: {:?}", facts(&j));
    }
    assert_eq!(level(&t, "cat /home/dana/project/a.txt"), Level::Free, "a full path inside a picked folder");
    assert_eq!(level(&t, "ls ../notes"), Level::Free, "into the other picked folder");
    assert_eq!(level(&ps(), "Get-Content C:\\Windows\\win.ini"), Level::Ask);
}

#[test]
fn a_file_that_may_hold_secrets_asks_every_time_even_to_read() {
    for (t, c) in [(posix(), "cat .env"), (posix(), "grep KEY config/credentials.json"), (ps(), "Get-Content .ssh\\id_ed25519"), (posix(), "cat < server.key")] {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::EveryTime, "{c}: {:?}", j.verdict);
        assert!(j.verdict.why.contains("secrets"), "{c}: {}", j.verdict.why);
    }
}

#[test]
fn an_unknown_command_asks() {
    for (t, c) in [(posix(), "mytool --go"), (posix(), "./build.sh"), (ps(), ".\\build.ps1"), (ps(), "Frobnicate-Thing"), (posix(), "node scripts/gen.js")] {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::Ask, "{c}: {:?}", j.verdict);
        assert_eq!(j.judgement.effects, vec![Effect::Unclear], "{c}");
    }
}

#[test]
fn deletes_overwrites_and_sends_ask_every_time() {
    let cases = [
        (posix(), "rm a.txt", Effect::Delete),
        (posix(), "git clean -fd", Effect::Delete),
        (posix(), "git reset --hard", Effect::Overwrite),
        (posix(), "cp a.txt b.txt", Effect::Overwrite),
        (posix(), "echo x > a.txt", Effect::Overwrite),
        (posix(), "git push", Effect::Send),
        (posix(), "curl -d @a.txt https://example.test", Effect::Send),
        (posix(), "npm publish", Effect::Send),
        (ps(), "Remove-Item a.txt", Effect::Delete),
        (ps(), "Set-Content a.txt 'x'", Effect::Overwrite),
        (ps(), "Invoke-RestMethod https://example.test -Method Post -Body $b", Effect::Send),
        (ps(), "Send-MailMessage -To a@b.test -Subject x", Effect::Send),
    ];
    for (t, c, e) in cases {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::EveryTime, "{c}: {:?}", j.verdict);
        assert!(j.judgement.effects.contains(&e), "{c}: {:?}", j.judgement.effects);
    }
}

#[test]
fn a_yes_for_the_task_covers_the_same_program_in_the_same_folder_and_never_a_delete() {
    let mut term = FakeTerminal::new();
    let r = script(
        posix(),
        &mut term,
        "Build my project",
        &[run("cargo build"), run("cargo test"), run("cargo test"), run_in("cargo test", "Notes"), run("rm -rf target"), run("rm -rf target")],
        |_| Answer::Task,
    );
    let titles: Vec<&str> = r.asked.iter().map(|q| q.judged.judgement.title.as_str()).collect();
    assert_eq!(titles, ["Run \"cargo build\"", "Run \"cargo test\"", "Run \"rm -rf target\"", "Run \"rm -rf target\""], "a yes for cargo in Project covers cargo there, not in Notes... {titles:?}");
    // cargo build was allowed for the task in Project; cargo test there runs without asking. In Notes it asks again.
    assert_eq!(r.asked[0].offers, vec![Answer::Once, Answer::Task, Answer::No]);
    assert_eq!(r.asked[1].judged.judgement.place, "/home/dana/notes (cargo)");
    for q in &r.asked[2..] {
        assert_eq!(q.judged.verdict.level, Level::EveryTime);
        assert_eq!(q.offers, vec![Answer::Once, Answer::No], "no yes for the task on a delete");
    }
    assert_eq!(term.ran.len(), 6);
}

#[test]
fn a_no_runs_nothing() {
    let mut term = FakeTerminal::new();
    let r = script(posix(), &mut term, "Tidy up", &[run("rm -rf notes"), run("ls; rm a.txt"), run("mytool")], |_| Answer::No);
    assert_eq!(r.asked.len(), 3);
    assert!(term.ran.is_empty(), "{:?}", term.ran);
}

#[test]
fn commands_run_where_the_person_said() {
    let mut term = FakeTerminal::new().prints("ls", "a.txt\n");
    script(posix(), &mut term, "Look", &[run("ls"), run_in("ls", "Notes/old")], |_| Answer::Once);
    assert_eq!(term.ran, [("ls".to_owned(), "/home/dana/project".to_owned()), ("ls".to_owned(), "/home/dana/notes/old".to_owned())]);
    let r = script(posix(), &mut FakeTerminal::new(), "Look", &[run_in("ls", "/etc")], |_| Answer::Once);
    assert!(r.told("outside the folders the person picked"), "a folder outside is refused by its text");
}

#[test]
fn installing_and_running_code_as_text_ask_every_time() {
    for (t, c, why) in [
        (posix(), "npm install left-pad", "installs"),
        (posix(), "pip install requests", "installs"),
        (posix(), "npx create-thing", "installs"),
        (ps(), "Install-Module Foo", "installs"),
        (posix(), "python -c 'print(1)'", "code that is given as text"),
        (posix(), "node -e 'x()'", "code that is given as text"),
        (ps(), "Add-Type -TypeDefinition $src", "code that is given as text"),
        (posix(), "crontab job.txt", "runs by itself later"),
        (ps(), "Register-ScheduledTask -TaskName x", "runs by itself later"),
        (ps(), "Set-ExecutionPolicy Unrestricted", "security settings"),
    ] {
        let j = judged(&t, c);
        assert_eq!(j.verdict.level, Level::EveryTime, "{c}: {:?}", j.verdict);
        assert!(j.verdict.why.contains(why), "{c}: {}", j.verdict.why);
    }
}

#[test]
fn signing_is_a_sign() {
    for c in ["gpg --detach-sign a.tar", "git commit -S -m x", "git tag -s v1 -m x"] {
        let j = judged(&posix(), c);
        assert!(j.judgement.effects.contains(&Effect::Sign), "{c}: {:?}", j.judgement.effects);
        assert_eq!(j.verdict.level, Level::EveryTime, "{c}");
    }
}
