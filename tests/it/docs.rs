//! End-to-end tests of `fdo completions` and `fdo man`.

use std::path::Path;
use std::process::Command;

use crate::support::Home;

const SHELLS: [&str; 4] = ["bash", "zsh", "fish", "elvish"];

/// Whether `program` is installed (tests that need it are skipped if not).
fn installed(program: &str) -> bool {
    Command::new("which")
        .arg(program)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// `fdo completions <shell>` written to a file in the home; its path.
fn script(home: &Home, shell: &str) -> std::path::PathBuf {
    let out = home
        .fdo()
        .args(["completions", shell])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let path = home.dir.path().join(format!("fdo.{shell}"));
    std::fs::write(&path, out).unwrap();
    path
}

#[test]
fn completions_for_each_shell() {
    let home = Home::new();
    for shell in SHELLS {
        let path = script(&home, shell);
        assert!(std::fs::metadata(&path).unwrap().len() > 0, "{shell}");
    }
}

#[test]
fn scripts_pass_the_shells_syntax_check() {
    let home = Home::new();
    for shell in ["bash", "zsh", "fish"] {
        if !installed(shell) {
            eprintln!("skipped: {shell} is not installed");
            continue;
        }
        let path = script(&home, shell);
        let out = Command::new(shell).arg("-n").arg(&path).output().unwrap();
        assert!(
            out.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn bash_registers_the_completion() {
    if !installed("bash") {
        eprintln!("skipped: bash is not installed");
        return;
    }
    let home = Home::new();
    let path = script(&home, "bash");
    let out = Command::new("bash")
        .args(["-c", "source \"$1\" && complete -p fdo", "_"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("fdo"));
}

#[test]
fn docs_need_no_database_or_config() {
    let home = Home::new();
    home.config("this is = not toml [\n");
    home.fdo()
        .env_remove("HOME")
        .env_remove("FERRODO_DB")
        .args(["completions", "bash"])
        .assert()
        .success();
    home.fdo()
        .env_remove("HOME")
        .env_remove("FERRODO_DB")
        .arg("man")
        .assert()
        .success();
    assert!(!home.db().exists());
    assert!(!Path::new(&home.dir.path().join(".local")).exists());
}

#[test]
fn unknown_shell_is_a_usage_error() {
    let home = Home::new();
    home.fdo()
        .args(["completions", "powershell"])
        .assert()
        .code(2);
}

#[test]
fn man_page_renders_without_warnings() {
    if !installed("groff") {
        eprintln!("skipped: groff is not installed");
        return;
    }
    let home = Home::new();
    let page = home
        .fdo()
        .arg("man")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let path = home.dir.path().join("fdo.1");
    std::fs::write(&path, page).unwrap();
    let out = Command::new("groff")
        .args(["-man", "-ww", "-z"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn outputs_end_with_one_newline() {
    let home = Home::new();
    for args in [&["man"][..], &["completions", "bash"]] {
        let out = home
            .fdo()
            .args(args)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        assert!(out.ends_with(b"\n"), "{args:?}");
        assert!(!out.ends_with(b"\n\n"), "{args:?}");
    }
}

/// The committed man page and completion scripts (shipped in the release
/// archives and the crate) match what `fdo` prints now.
#[test]
fn generated_docs_are_up_to_date() {
    let home = Home::new();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/generated");
    let files: [(&[&str], &str); 5] = [
        (&["man"], "fdo.1"),
        (&["completions", "bash"], "completions/fdo.bash"),
        (&["completions", "zsh"], "completions/_fdo"),
        (&["completions", "fish"], "completions/fdo.fish"),
        (&["completions", "elvish"], "completions/fdo.elv"),
    ];
    for (args, file) in files {
        let printed = home
            .fdo()
            .args(args)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let committed = std::fs::read(dir.join(file)).unwrap_or_default();
        assert!(
            printed == committed,
            "docs/generated/{file} is out of date; run scripts/generate-docs.sh"
        );
    }
}
