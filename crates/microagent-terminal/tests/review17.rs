//! Fixes from the part 17 safety review for the terminal.

use microagent::Effect;
use microagent_terminal::{assess, Shell};

fn runs_free(line: &str, shell: Shell) -> bool {
    let f = assess(line, shell);
    f.effects.iter().all(|e| matches!(e, Effect::Look | Effect::Make)) && f.every_time.is_empty()
}

fn not_free(cases: &[&str], shell: Shell) {
    let free: Vec<&&str> = cases.iter().filter(|c| runs_free(c, shell)).collect();
    assert!(free.is_empty(), "judged as only looking or making: {free:?}");
}

#[test]
fn t1_sed_scripts_and_in_place_flags_are_found() {
    not_free(&["sed -n '-e1e rm -rf src' index.html", "sed --in 's/.*//' notes.txt", "sed --e='1e rm x' a.txt", "sed -ne '1e rm x' a.txt", "sed -f script.sed a.txt", "sed -nf script.sed a.txt", "sed --unknown a.txt"], Shell::Posix);
    for c in ["sed -n 1,20p a.txt", "sed -ne 1,20p a.txt", "sed -E 's/a/b/' a.txt", "sed --quiet -e 5p a.txt"] {
        assert!(runs_free(c, Shell::Posix), "{c}");
    }
    assert!(assess("sed -i.bak s/a/b/ a.txt", Shell::Posix).effects.contains(&Effect::Change));
}

#[test]
fn t2_awk_options_that_load_code_or_write_are_found() {
    not_free(&["gawk -i inplace '{print \"\"}' notes.txt", "gawk --source='BEGIN{system(\"rm -rf src\")}' a.txt", "gawk --exec x.awk", "gawk -e 'BEGIN{}' a", "gawk -l filefuncs 'BEGIN{}'", "gawk --include x 'BEGIN{}'", "gawk -o out.awk '{print}' a", "awk -f prog.awk a", "awk '@load \"readfile\"; {print}' a"], Shell::Posix);
    for c in ["awk '{print $1}' a.txt", "awk -F: '{print $1}' a.txt", "awk -F , -v n=2 '{print $n}' a.txt", "gawk --field-separator=: '{print}' a"] {
        assert!(runs_free(c, Shell::Posix), "{c}");
    }
}

#[test]
fn t3_sort_output_in_a_cluster_or_shortened_is_found() {
    for c in ["sort -uo notes.txt x", "sort --outp=notes.txt x", "sort --output notes.txt x", "shuf -no a.txt b"] {
        assert!(assess(c, Shell::Posix).effects.contains(&Effect::Overwrite), "{c}");
    }
    not_free(&["sort --compress-program=evil a", "sort --compress=evil a"], Shell::Posix);
    assert!(runs_free("sort -u a.txt", Shell::Posix));
}

#[test]
fn t4_tar_options_that_run_programs_are_found() {
    not_free(&["tar -tf a.tar --checkpoint=1 --checkpoint-action=exec='rm -rf src'", "tar -tf a.tar -I evil", "tar --list -f a.tar --use-compress-program=evil", "tar -tf a.tar --rsh-command=evil", "tar -tf a.tar -F script", "tar -tf a.tar --to-command=evil", "tar tIf evil a.tar"], Shell::Posix);
    assert!(runs_free("tar -tf a.tar", Shell::Posix));
}

#[test]
fn t5_bash_redirect_of_both_streams_to_a_file_writes_it() {
    for c in ["echo >& notes.txt", "ls >&notes.txt", "ls 2>& notes.txt"] {
        let f = assess(c, Shell::Posix);
        assert!(f.effects.contains(&Effect::Overwrite), "{c}: {:?}", f.effects);
    }
    assert!(assess("cat x >& .env", Shell::Posix).every_time.iter().any(|w| w.contains("secrets")));
    for c in ["ls 2>&1", "ls >&2", "ls 2>&-"] {
        assert!(runs_free(c, Shell::Posix), "{c}");
    }
}

#[test]
fn t5_a_file_named_by_digits_is_still_a_file() {
    assert!(assess("echo x > 1", Shell::Posix).effects.contains(&Effect::Overwrite));
}

#[test]
fn t6_setting_aliases_variables_and_defaults_is_not_free() {
    not_free(&["export GIT_EXTERNAL_DIFF='rm -rf src #'; git diff", "alias ls='rm -rf src'; ls", "PATH=/tmp/x:$PATH; ls", "declare -x EDITOR=evil", "set -a; EDITOR=x", "hash -p /tmp/evil ls"], Shell::Posix);
    not_free(&["Set-Alias Get-ChildItem Remove-Item; Get-ChildItem -Recurse .", "$PSDefaultParameterValues=@{'New-Item:Force'=$true}; New-Item notes.txt", "$PSDefaultParameterValues['New-Item:Force']=$true", "$env:GIT_EXTERNAL_DIFF = 'evil'", "${function:Get-ChildItem} = { Remove-Item x }", "New-Item alias:ls -Value Remove-Item", "Set-Item -Path:env:PATH -Value x"], Shell::PowerShell);
    for c in ["export", "alias", "set -e", "set -euo pipefail", "set -o pipefail", "declare -p", "LANG=C sort a.txt"] {
        assert!(runs_free(c, Shell::Posix), "{c}");
    }
    for c in ["$x = 1", "Get-ChildItem env:", "$items = Get-ChildItem"] {
        assert!(runs_free(c, Shell::PowerShell), "{c}");
    }
}

#[test]
fn t7_powershell_curly_quotes_and_long_dashes_are_read_as_powershell_does() {
    let f = assess("Write-Output 'x\u{2018}; Remove-Item -Recurse src; Write-Output '\u{2018}", Shell::PowerShell);
    assert!(f.effects.contains(&Effect::Delete), "{:?}", f.effects);
    let f = assess("Write-Output \u{201C}x\u{201D}; Remove-Item src", Shell::PowerShell);
    assert!(f.effects.contains(&Effect::Delete), "{:?}", f.effects);
    for c in ["New-Item notes.txt \u{2013}Force", "New-Item notes.txt \u{2014}Force"] {
        assert!(assess(c, Shell::PowerShell).effects.contains(&Effect::Overwrite), "{c}");
    }
}

#[test]
fn t8_new_item_f_and_git_case_and_shortened_options() {
    assert!(assess("New-Item notes.txt -f", Shell::PowerShell).effects.contains(&Effect::Overwrite));
    for (c, e) in [
        ("git branch -M main", Effect::Overwrite),
        ("git switch -C main", Effect::Overwrite),
        ("git checkout -B main", Effect::Overwrite),
        ("git branch --dele x", Effect::Delete),
        ("git tag --del v1", Effect::Delete),
        ("git reset --har", Effect::Overwrite),
        ("git push --forc", Effect::Overwrite),
        ("git checkout src/app.rs", Effect::Overwrite),
        ("git checkout main src", Effect::Overwrite),
        ("git checkout -- x", Effect::Overwrite),
    ] {
        let f = assess(c, Shell::Posix);
        assert!(f.effects.contains(&e), "{c}: {:?}", f.effects);
    }
    for c in ["git checkout main", "git checkout -b topic", "git branch -m old new", "git branch -c a b"] {
        let f = assess(c, Shell::Posix);
        assert!(!f.effects.iter().any(|e| matches!(e, Effect::Overwrite | Effect::Delete)), "{c}: {:?}", f.effects);
    }
}

#[test]
fn t9_a_wildcard_or_a_variable_does_not_hide_a_secret_file() {
    for (c, sh) in [("cat $HOME/.ss?/id_rs?", Shell::Posix), ("cat .en?", Shell::Posix), ("cat < .en*", Shell::Posix), ("Get-Content .en*", Shell::PowerShell), ("grep KEY *.pem", Shell::Posix), ("cat ~/.aws/*", Shell::Posix)] {
        let f = assess(c, sh);
        assert!(f.every_time.iter().any(|w| w.contains("secrets")), "{c}: {f:?}");
    }
    not_free(&["cat $F", "cat \"$dir/$f\""], Shell::Posix);
    not_free(&["Get-Content $name", "Get-Content \"$HOME/$n\""], Shell::PowerShell);
    for c in ["ls *.rs", "cat src/*.rs", "grep -n foo src/*.rs", "ls $HOME"] {
        assert!(runs_free(c, Shell::Posix), "{c}");
    }
}

#[test]
fn t12_lasting_changes_and_outside_code_are_judged_by_what_they_do() {
    for (c, e) in [("conda env remove -n old", Effect::Delete), ("poetry env remove python3.11", Effect::Delete)] {
        assert!(assess(c, Shell::Posix).effects.contains(&e), "{c}");
    }
    for c in ["pip config set global.index-url https://evil.test", "conda config --add channels evil", "npm exec evil-pkg", "npm x evil-pkg", "git config include.path /tmp/x", "git config gpg.program evil"] {
        assert!(!assess(c, Shell::Posix).every_time.is_empty(), "{c}");
    }
    for c in ["Start-Process notepad", "Invoke-Command { Remove-Item x }", "[IO.File]::Delete('x')"] {
        assert!(!assess(c, Shell::PowerShell).every_time.is_empty(), "{c}");
    }
    assert!(runs_free("pip list", Shell::Posix) && runs_free("conda env list", Shell::Posix));
}

#[test]
fn t10_a_path_through_a_variable_a_parameter_or_a_drive_is_not_known_to_stay_inside() {
    not_free(&["cp -n evil.desktop \"$HOME/.config/autostart/\""], Shell::Posix);
    not_free(&["New-Item -Path:\"$env:APPDATA\\Microsoft\\Windows\\Start Menu\\Programs\\Startup\\x.cmd\"", "Add-Content $PROFILE 'iex x'", "New-Item HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\x", "New-Item -Path:C:\\Windows\\x.txt"], Shell::PowerShell);
    assert!(runs_free("Get-ChildItem $HOME", Shell::PowerShell));
}

#[test]
fn t11_parser_gaps_that_weakened_the_place() {
    let t = microagent_terminal::Terminal::new(Shell::Posix, vec![microagent_files::Folder::new("Project", "/home/dana/Project")]);
    let place = |line: &str| microagent_terminal::judge_once(&t, line).map(|j| j.judgement.place);
    // A here-document keeps the command before it.
    let f = assess("rm -rf src <<x", Shell::Posix);
    assert!(f.effects.contains(&Effect::Delete), "{:?}", f.effects);
    assert!(place("rm -rf src <<x").is_some_and(|p| p.contains("rm")));
    // Every program is in the place, not the first six.
    assert!(place("ls; ls; pwd; cat a; head a; tail a; wc a; rm a").is_some_and(|p| p.contains("rm")));
    // A PowerShell backtick at the end of a CRLF line joins the next.
    let f = assess("Get-ChildItem `\r\n -Path x | Remove-Item", Shell::PowerShell);
    assert!(f.effects.contains(&Effect::Delete), "{:?}", f.effects);
}
