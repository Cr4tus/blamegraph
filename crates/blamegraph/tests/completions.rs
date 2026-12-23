//! `blamegraph completions <shell>` prints a script that knows the subcommands and options.

use assert_cmd::Command;

fn script(shell: &str) -> String {
    let out = Command::cargo_bin("blamegraph")
        .unwrap()
        .args(["completions", shell])
        .output()
        .unwrap();
    assert!(out.status.success(), "{shell}: {:?}", out.status);
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn every_shell_gets_a_script_that_names_the_subcommands() {
    for shell in ["bash", "zsh", "fish", "elvish", "powershell"] {
        let s = script(shell);
        for word in ["gate", "compare", "doctor", "completions"] {
            assert!(s.contains(word), "{shell} script lacks {word}");
        }
    }
}

#[test]
fn the_bash_script_completes_options_of_gate() {
    let s = script("bash");
    assert!(s.contains("--base-ref") && s.contains("--head-ref"));
}

#[test]
fn an_unknown_shell_is_a_usage_error() {
    let out = Command::cargo_bin("blamegraph")
        .unwrap()
        .args(["completions", "tcsh"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
