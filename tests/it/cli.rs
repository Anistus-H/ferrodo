//! End-to-end tests of the `fdo` binary: exit codes, environment, stderr.

use predicates::prelude::PredicateBooleanExt;

use crate::support::Home;

#[test]
fn add_then_undo() {
    let home = Home::new();
    home.fdo()
        .args(["add", "Buy", "milk"])
        .assert()
        .success()
        .stdout("added 1: Buy milk\n")
        .stderr("");
    home.fdo()
        .arg("undo")
        .assert()
        .success()
        .stdout("undid: add 1\n");
}

#[test]
fn db_flag_beats_env() {
    let home = Home::new();
    let flag = home.dir.path().join("flag.db");
    home.fdo()
        .args(["--db", flag.to_str().unwrap(), "add", "x"])
        .assert()
        .success();
    assert!(flag.exists());
    assert!(!home.db().exists());
}

#[test]
fn empty_ferrodo_db_is_unset() {
    let home = Home::new();
    home.fdo()
        .env("FERRODO_DB", "")
        .args(["add", "x"])
        .assert()
        .success();
    let default = home.dir.path().join(".local/share/ferrodo/ferrodo.db");
    assert!(default.exists(), "{}", default.display());
}

#[test]
fn bad_now_is_a_runtime_error() {
    let home = Home::new();
    home.fdo()
        .env("FERRODO_NOW", "yesterday")
        .arg("undo")
        .assert()
        .code(1)
        .stderr(predicates::str::starts_with(
            "error: invalid value \"yesterday\" for FERRODO_NOW\nhint: ",
        ));
}

#[test]
fn a_hash_id_is_a_usage_error() {
    let home = Home::new();
    home.fdo()
        .args(["add", "x", "--parent", "#1"])
        .assert()
        .code(2)
        .stderr(predicates::str::contains("task IDs are numbers like 12"));
    assert!(!home.db().exists());
}

#[test]
fn no_command_without_a_terminal() {
    let home = Home::new();
    home.fdo()
        .assert()
        .code(2)
        .stdout("")
        .stderr("error: the TUI needs a terminal; see 'fdo --help'\n");
    assert!(!home.db().exists());
}

#[test]
fn tui_command_without_a_terminal() {
    let home = Home::new();
    home.fdo()
        .arg("tui")
        .assert()
        .code(2)
        .stdout("")
        .stderr("error: the TUI needs a terminal; see 'fdo --help'\n");
    assert!(!home.db().exists());
}

#[test]
fn errors_go_to_stderr() {
    let home = Home::new();
    home.fdo()
        .args(["add", "x", "--parent", "9"])
        .assert()
        .code(3)
        .stdout("")
        .stderr("error: task 9 not found\n");
}

#[test]
fn a_hash_id_in_a_list_is_a_usage_error() {
    let home = Home::new();
    home.fdo()
        .args(["done", "#12"])
        .assert()
        .code(2)
        .stderr(predicates::str::contains("task IDs are numbers like 12"));
}

#[test]
fn done_undo_round_trip() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    home.fdo()
        .args(["done", "1"])
        .assert()
        .success()
        .stdout("completed 1\n");
    home.fdo()
        .arg("undo")
        .assert()
        .success()
        .stdout("undid: complete 1\n");
}

#[test]
fn quiet_never_hides_errors() {
    let home = Home::new();
    home.fdo()
        .args(["-q", "done", "99"])
        .assert()
        .code(3)
        .stdout("")
        .stderr("error: task 99 not found\n");
}

#[test]
fn errors_are_colored_on_always() {
    // A config error happens before the database is opened: the labels are
    // colored all the same.
    let home = Home::new();
    let config = home.config("[general\n");
    let err = home
        .fdo()
        .args(["--color", "always", "--config"])
        .arg(&config)
        .arg("list")
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    let err = String::from_utf8(err).unwrap();
    assert!(err.starts_with("\x1b[1;31merror:\x1b[0m "), "{err}");
    assert!(err.contains("\x1b[36mhint:\x1b[0m "), "{err}");
}

#[test]
fn piped_errors_have_no_color() {
    let home = Home::new();
    home.fdo()
        .args(["--color", "auto", "done", "99"])
        .assert()
        .code(3)
        .stderr("error: task 99 not found\n");
}

#[test]
fn piped_listings_have_no_color() {
    let home = Home::new();
    home.fdo()
        .args(["add", "late due:2026-10-01"])
        .assert()
        .success();
    let out = home
        .fdo()
        .arg("list")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("Oct 01"), "{out}");
    assert!(!out.contains('\x1b'), "{out}");
}

#[test]
fn color_always_when_piped() {
    let home = Home::new();
    let long = "word ".repeat(40);
    home.fdo()
        .args(["add", &format!("{long}due:2026-10-01")])
        .assert()
        .success();
    let out = home
        .fdo()
        .args(["--color", "always", "list"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("\x1b[31mOct 01\x1b[0m"), "{out}");
    assert!(
        out.contains(long.trim_end()),
        "a piped title is never cut: {out}"
    );
}

#[test]
fn no_color_is_respected() {
    let home = Home::new();
    home.fdo()
        .args(["add", "late due:2026-10-01"])
        .assert()
        .success();
    let out = home
        .fdo()
        .env("NO_COLOR", "1")
        .args(["--color", "auto", "list"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(!String::from_utf8(out).unwrap().contains('\x1b'));
}

#[test]
fn an_empty_list_says_so_on_stderr() {
    let home = Home::new();
    home.fdo()
        .arg("list")
        .assert()
        .success()
        .stdout("")
        .stderr("no tasks\n");
}

#[test]
fn json_is_never_colored() {
    let home = Home::new();
    home.fdo()
        .args(["add", "Pay rent due:today"])
        .assert()
        .success();
    let out = home
        .fdo()
        .args(["--color", "always", "list", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(!out.contains('\x1b'), "{out}");
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value.as_array().map(Vec::len), Some(1), "{out}");
    assert_eq!(value[0]["title"], "Pay rent", "{out}");
}

#[test]
fn json_show_not_found() {
    let home = Home::new();
    home.fdo()
        .args(["show", "--json", "99"])
        .assert()
        .code(3)
        .stdout("")
        .stderr(predicates::str::starts_with("error: "));
}

/// `fdo` with this `EDITOR` (and no `VISUAL`).
fn with_editor(home: &Home, editor: &str) -> assert_cmd::Command {
    let mut fdo = home.fdo();
    fdo.env("VISUAL", "").env("EDITOR", editor);
    fdo
}

fn stdout_of(fdo: &mut assert_cmd::Command) -> String {
    String::from_utf8(fdo.assert().success().get_output().stdout.clone()).unwrap()
}

#[test]
fn note_with_an_editor() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    with_editor(&home, r"printf 'from the editor\n' >")
        .args(["note", "1"])
        .assert()
        .success()
        .stdout("edited 1\n");
    let shown = stdout_of(home.fdo().args(["show", "1"]));
    assert!(shown.ends_with("\nfrom the editor\n"), "{shown}");
}

#[test]
fn a_failing_editor_changes_nothing() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    with_editor(&home, "false")
        .args(["edit", "1", "--edit-note", "p:h"])
        .assert()
        .code(1)
        .stdout("")
        .stderr("error: the editor exited with an error; nothing was changed\n");
    let shown = stdout_of(home.fdo().args(["show", "1"]));
    assert!(!shown.contains("Priority"), "{shown}");
}

#[test]
fn add_with_an_editor() {
    let home = Home::new();
    with_editor(&home, "printf 'n' >")
        .args(["add", "--edit-note", "x"])
        .assert()
        .success();
    let shown = stdout_of(home.fdo().args(["show", "1"]));
    assert!(shown.ends_with("\nn\n"), "{shown}");
}

#[test]
fn notes_are_kept_when_edit_fails() {
    let home = Home::new();
    home.fdo().args(["add", "P"]).assert().success();
    home.fdo()
        .args(["add", "s", "--parent", "1"])
        .assert()
        .success();
    let output = with_editor(&home, "printf 'typed' >")
        .args(["edit", "2", "--edit-note", "@work"])
        .assert()
        .code(2)
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let path = stderr
        .lines()
        .find_map(|line| line.strip_prefix("your notes are saved in "))
        .unwrap_or_else(|| panic!("{stderr}"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "typed");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn edit_from_the_shell() {
    let home = Home::new();
    home.fdo().args(["add", "a +x"]).assert().success();
    home.fdo()
        .args(["edit", "1", "p:h", "due:fri", "-x"])
        .assert()
        .success()
        .stdout("edited 1\n");
    let shown = stdout_of(home.fdo().args(["show", "1"]));
    assert!(shown.contains("Priority   high"), "{shown}");
    assert!(!shown.contains("+x"), "{shown}");
}

#[test]
fn project_rename_then_list() {
    let home = Home::new();
    home.fdo().args(["add", "a @work"]).assert().success();
    home.fdo()
        .args(["project", "rename", "work", "job"])
        .assert()
        .success()
        .stdout("renamed project work to job (1 task)\n");
    let listed = stdout_of(home.fdo().args(["list", "@job"]));
    assert!(listed.contains(" a "), "{listed}");
    home.fdo()
        .args(["list", "@work"])
        .assert()
        .success()
        .stdout("")
        .stderr("no tasks\n");
}

#[test]
fn tag_merge_then_undo() {
    let home = Home::new();
    home.fdo().args(["add", "a +bug"]).assert().success();
    home.fdo().args(["add", "b +defect"]).assert().success();
    home.fdo()
        .args(["tag", "rename", "bug", "defect"])
        .assert()
        .success()
        .stdout("merged tag bug into defect (1 task moved)\n");
    home.fdo().arg("undo").assert().success();
    let tags = stdout_of(home.fdo().arg("tags"));
    assert!(tags.contains("+bug"), "{tags}");
    assert!(tags.contains("+defect"), "{tags}");
}

#[test]
fn crash_message_only_on_panic() {
    // The crash hook is installed for every run; ordinary errors keep their
    // own message and exit code.
    let home = Home::new();
    home.fdo()
        .args(["done", "99"])
        .assert()
        .code(3)
        .stderr(predicates::str::contains("crashed").not());
}
