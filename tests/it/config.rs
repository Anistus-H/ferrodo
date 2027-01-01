//! End-to-end tests of the configuration file.

use crate::support::Home;

#[test]
fn broken_config_stops_commands() {
    let home = Home::new();
    let file = home.config("[ui]\nsidebr = 1\n");
    let expected = format!(
        "error: {}:2:1: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)\nhint: run 'fdo config check' to check it\n",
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

/// This home's default config file.
fn default_config(home: &Home) -> std::path::PathBuf {
    home.dir.path().join("config/ferrodo/config.toml")
}

#[test]
fn config_path_lists_both() {
    let home = Home::new();
    home.fdo()
        .args(["--config", "/c/x.toml", "--db", "/d/y.db", "config", "path"])
        .assert()
        .success()
        .stdout("config: /c/x.toml (not found)\ndatabase: /d/y.db\n");
    let file = default_config(&home);
    home.fdo()
        .args(["config", "path"])
        .assert()
        .success()
        .stdout(format!(
            "config: {} (not found)\ndatabase: {}\n",
            file.display(),
            home.db().display()
        ));
    home.config("");
    home.fdo()
        .args(["-q", "config", "path"])
        .assert()
        .success()
        .stdout(format!(
            "config: {}\ndatabase: {}\n",
            file.display(),
            home.db().display()
        ));
    assert!(!home.db().exists(), "config path opened the database");
}

#[test]
fn config_init_writes_then_refuses() {
    let home = Home::new();
    let file = default_config(&home);
    home.fdo()
        .args(["config", "init"])
        .assert()
        .success()
        .stdout(format!("wrote {}\n", file.display()));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        ferrodo::config::DEFAULT_TEXT
    );
    std::fs::write(&file, "# mine\n").unwrap();
    home.fdo()
        .args(["config", "init"])
        .assert()
        .code(4)
        .stdout("")
        .stderr(format!(
            "error: {} already exists\nhint: use --force to replace it\n",
            file.display()
        ));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# mine\n");
    home.fdo()
        .args(["-q", "config", "init", "--force"])
        .assert()
        .success()
        .stdout("");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        ferrodo::config::DEFAULT_TEXT
    );
    // A named file goes where it is named, directories included.
    let named = home.dir.path().join("a/b/c.toml");
    home.fdo()
        .args(["--config", named.to_str().unwrap(), "config", "init"])
        .assert()
        .success();
    assert!(named.exists());
}

#[test]
fn config_check_reports() {
    let home = Home::new();
    let file = default_config(&home);
    home.fdo()
        .args(["config", "check"])
        .assert()
        .success()
        .stdout(format!(
            "no config file at {}; using the defaults\n",
            file.display()
        ));
    home.config("[general]\nundo_depth = 5\n");
    home.fdo()
        .args(["config", "check"])
        .assert()
        .success()
        .stdout(format!("config ok: {}\n", file.display()));
    home.config("[ui]\nsidebr = 1\nzz = 2\n");
    let shown = file.display();
    home.fdo()
        .args(["config", "check"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(format!(
            "error: {shown}:2:1: unknown key \"sidebr\" in [ui] (did you mean \"sidebar\"?)\n\
             error: {shown}:3:1: unknown key \"zz\" in [ui]\n"
        ));
    home.fdo()
        .args(["--config", "/nonexistent/x.toml", "config", "check"])
        .assert()
        .code(1)
        .stderr(predicates::str::starts_with(
            "error: config file /nonexistent/x.toml not found\n",
        ));
}

#[test]
fn config_commands_run_with_a_broken_config() {
    let home = Home::new();
    home.config("nope = 1\n");
    home.fdo().args(["config", "path"]).assert().success();
    home.fdo().args(["config", "check"]).assert().code(1);
    home.fdo()
        .args(["config", "init", "--force"])
        .assert()
        .success();
    home.fdo()
        .arg("list")
        .assert()
        .success()
        .stderr("no tasks\n");
}

#[test]
fn config_commands_without_a_home() {
    let home = Home::new();
    let fdo = || {
        let mut fdo = home.fdo();
        fdo.env_remove("HOME").env_remove("XDG_CONFIG_HOME");
        fdo
    };
    fdo()
        .args(["config", "init"])
        .assert()
        .code(1)
        .stderr("error: no config directory (HOME is not set)\nhint: use --config PATH\n");
    fdo()
        .args(["config", "path"])
        .assert()
        .success()
        .stdout(format!(
            "config: (no config directory)\ndatabase: {}\n",
            home.db().display()
        ));
    fdo()
        .args(["config", "check"])
        .assert()
        .success()
        .stdout("no config directory; using the defaults\n");
}

#[test]
fn config_init_makes_private_directories() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    home.fdo().args(["config", "init"]).assert().success();
    for dir in ["config", "config/ferrodo"] {
        let mode = std::fs::metadata(home.dir.path().join(dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{dir}: {mode:o}");
    }
}

#[test]
fn config_init_writes_through_a_symlink() {
    let home = Home::new();
    let file = default_config(&home);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let dotfiles = home.dir.path().join("dotfiles");
    std::fs::create_dir(&dotfiles).unwrap();
    let real = dotfiles.join("ferrodo.toml");
    std::fs::write(&real, "# mine\n").unwrap();
    std::os::unix::fs::symlink(&real, &file).unwrap();
    home.fdo()
        .args(["config", "init", "--force"])
        .assert()
        .success();
    assert!(
        file.symlink_metadata().unwrap().is_symlink(),
        "the link was replaced"
    );
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        ferrodo::config::DEFAULT_TEXT
    );
    // A dangling link (relative): init creates its target.
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink("../../dotfiles/new.toml", &file).unwrap();
    home.fdo().args(["config", "check"]).assert().success();
    home.fdo().args(["config", "init"]).assert().success();
    assert!(file.symlink_metadata().unwrap().is_symlink());
    assert_eq!(
        std::fs::read_to_string(dotfiles.join("new.toml")).unwrap(),
        ferrodo::config::DEFAULT_TEXT
    );
}

#[test]
fn named_config_hint_keeps_the_flag() {
    let home = Home::new();
    let broken = home.dir.path().join("c.toml");
    std::fs::write(&broken, "nope = 1\n").unwrap();
    home.fdo()
        .args(["--config", broken.to_str().unwrap(), "list"])
        .assert()
        .code(1)
        .stderr(predicates::str::ends_with(format!(
            "hint: run 'fdo --config {} config check' to check it\n",
            broken.display()
        )));
}

#[test]
fn config_edit_checks_after_editing() {
    let home = Home::new();
    let file = default_config(&home);
    // No file yet: it's written from the template, then opened.
    home.fdo()
        .env("VISUAL", "true")
        .args(["config", "edit"])
        .assert()
        .success()
        .stdout(format!("config ok: {}\n", file.display()));
    assert!(std::fs::read_to_string(&file).unwrap().contains("[keys]"));
    // A mistake made in the editor is reported (exit 1).
    home.fdo()
        .env(
            "VISUAL",
            "sh -c 'printf \"[ui]\\ntheme = 1\\n\" > \"$1\"' sh",
        )
        .args(["config", "edit"])
        .assert()
        .code(1)
        .stderr(predicates::str::contains(
            "2:9: theme must be a string, one of auto",
        ));
    // The editor still opens when the file is broken (it's what fixes it).
    home.fdo()
        .env(
            "VISUAL",
            "sh -c 'printf \"[ui]\\ntheme = \\\"terminal\\\"\\n\" > \"$1\"' sh",
        )
        .args(["config", "edit"])
        .assert()
        .success()
        .stdout(format!("config ok: {}\n", file.display()));
}
