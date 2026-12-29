//! End-to-end tests of the configuration file.

use crate::support::Home;

#[test]
fn broken_config_stops_commands() {
    let home = Home::new();
    let file = home.config("[ui]\nsidebr = 1\n");
    let expected = format!(
        "error: {}:2:1: unknown key \"sidebr\" in [ui]\nhint: run 'fdo config check' to check it\n",
        file.display()
    );
    for args in [&["list"][..], &["-q", "add", "x"][..]] {
        home.fdo()
            .args(args)
            .assert()
            .code(1)
            .stdout("")
            .stderr(expected.clone());
    }
    assert!(!home.db().exists(), "the database was opened");
}

#[test]
fn config_flag_beats_variable() {
    let home = Home::new();
    let broken = home.dir.path().join("broken.toml");
    std::fs::write(&broken, "nope = 1\n").unwrap();
    let good = home.dir.path().join("good.toml");
    std::fs::write(&good, "[general]\nundo_depth = 5\n").unwrap();
    home.fdo()
        .env("FERRODO_CONFIG", &broken)
        .args(["--config", good.to_str().unwrap(), "add", "x"])
        .assert()
        .success();
    home.fdo()
        .env("FERRODO_CONFIG", &broken)
        .args(["add", "x"])
        .assert()
        .code(1);
}

#[test]
fn empty_config_variable_is_unset() {
    let home = Home::new();
    home.config("[ui]\nsidebr = 1\n");
    // Empty: the default path is used, so its problem shows.
    home.fdo()
        .env("FERRODO_CONFIG", "")
        .arg("list")
        .assert()
        .code(1);
}

#[test]
fn missing_explicit_config() {
    let home = Home::new();
    home.fdo()
        .args(["--config", "/nonexistent/x.toml", "list"])
        .assert()
        .code(1)
        .stderr(predicates::str::starts_with(
            "error: config file /nonexistent/x.toml not found\nhint: ",
        ));
}

#[test]
fn undo_depth_applies() {
    let home = Home::new();
    home.config("[general]\nundo_depth = 1\n");
    for title in ["a", "b"] {
        home.fdo().args(["add", title]).assert().success();
    }
    home.fdo()
        .arg("undo")
        .assert()
        .success()
        .stdout("undid: add 2\n");
    home.fdo()
        .arg("undo")
        .assert()
        .success()
        .stdout("nothing to undo\n");
}

#[test]
fn auto_complete_parent_applies() {
    let home = Home::new();
    home.config("[general]\nauto_complete_parent = true\n");
    home.fdo().args(["add", "p"]).assert().success();
    home.fdo()
        .args(["add", "s", "--parent", "1"])
        .assert()
        .success();
    home.fdo().args(["done", "2"]).assert().success();
    home.fdo()
        .args(["show", "1", "--json"])
        .assert()
        .success()
        // The parent's own status (two spaces in); its subtasks are deeper.
        .stdout(predicates::str::contains("\n  \"status\": \"done\""));
}

#[test]
fn date_format_from_config() {
    let home = Home::new();
    home.config("[ui]\ndate_format = \"%d/%m\"\n");
    home.fdo()
        .args(["add", "a", "due:2026-10-19"])
        .assert()
        .success();
    home.fdo()
        .arg("list")
        .assert()
        .success()
        .stdout(predicates::str::contains("19/10"));
}

#[test]
fn config_editor_beats_visual() {
    let home = Home::new();
    home.config("[general]\neditor = \"sh -c 'printf configured > \\\"$1\\\"' sh\"\n");
    home.fdo().args(["add", "x"]).assert().success();
    home.fdo()
        .env("VISUAL", "false")
        .args(["note", "1"])
        .assert()
        .success();
    home.fdo()
        .args(["show", "1"])
        .assert()
        .success()
        .stdout(predicates::str::contains("configured"));
}
