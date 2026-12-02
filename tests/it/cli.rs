//! End-to-end tests of the `fdo` binary: exit codes, environment, stderr.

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
        .stderr("error: the TUI needs a terminal\nhint: see 'fdo --help'\n");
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
