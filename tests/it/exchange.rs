//! End-to-end tests of `fdo export` and `fdo import`.

use std::os::unix::fs::PermissionsExt;

use ferrodo::exchange::ExportFile;

use crate::support::Home;

fn stdout_of(cmd: &mut assert_cmd::Command) -> String {
    String::from_utf8(cmd.assert().success().get_output().stdout.clone()).unwrap()
}

#[test]
fn export_to_stdout_and_file() {
    let home = Home::new();
    home.fdo().args(["add", "a", "@work"]).assert().success();
    home.fdo().args(["add", "b"]).assert().success();
    let json = stdout_of(home.fdo().arg("export"));
    let file: ExportFile = serde_json::from_str(&json).unwrap();
    assert_eq!(file.tasks.len(), 2);

    let out = home.dir.path().join("backup.json");
    home.fdo()
        .args(["export", "-o", out.to_str().unwrap()])
        .assert()
        .success()
        .stdout(format!(
            "exported 2 tasks and 1 project to {}\n",
            out.display()
        ));
    let mode = std::fs::metadata(&out).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), json);

    // A second export replaces the file.
    home.fdo().args(["add", "c"]).assert().success();
    home.fdo()
        .args(["-q", "export", "-o", out.to_str().unwrap()])
        .assert()
        .success()
        .stdout("");
    let again: ExportFile = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(again.tasks.len(), 3);
}

/// `fdo` on another database in the same home.
fn other_db(home: &Home) -> assert_cmd::Command {
    let mut fdo = home.fdo();
    fdo.env("FERRODO_DB", home.dir.path().join("other.db"))
        .current_dir(home.dir.path());
    fdo
}

#[test]
fn round_trip_between_databases() {
    let home = Home::new();
    for args in [
        &[
            "add",
            "Plan trip",
            "@travel",
            "+fun",
            "p:h",
            "due:2026-10-20",
        ][..],
        &[
            "add",
            "book flights",
            "--parent",
            "1",
            "--note",
            "window seat",
        ],
        &["add", "water plants", "every:3d", "due:today"],
        &["add", "old thing"],
        &["done", "4"],
        &["add", "gone"],
        &["delete", "5"],
    ] {
        home.fdo().args(args).assert().success();
    }
    let a = home.dir.path().join("a.json");
    home.fdo()
        .args(["export", "--include-deleted", "-o", a.to_str().unwrap()])
        .assert()
        .success();
    other_db(&home)
        .args(["import", "a.json"])
        .assert()
        .success()
        .stdout("imported: 5 added, 0 updated, 0 unchanged\n");
    other_db(&home)
        .args(["export", "--include-deleted", "-o", "b.json"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read_to_string(home.dir.path().join("b.json")).unwrap(),
        std::fs::read_to_string(&a).unwrap()
    );
}

#[test]
fn import_from_stdin() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    let json = stdout_of(home.fdo().arg("export"));
    other_db(&home)
        .args(["import", "-"])
        .write_stdin(json)
        .assert()
        .success()
        .stdout("imported: 1 added, 0 updated, 0 unchanged\n");
    other_db(&home)
        .arg("undo")
        .assert()
        .success()
        .stdout("undid: import stdin\n");
}

#[test]
fn bad_file_names_the_field() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    let json = stdout_of(home.fdo().arg("export"));
    let bad = json.replacen("\"due\": null", "\"due\": \"x\"", 1);
    std::fs::write(home.dir.path().join("f.json"), bad).unwrap();
    other_db(&home)
        .args(["import", "f.json"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(
            "error: f.json: tasks[0].due: \"x\" is not a date (YYYY-MM-DD)\n\
             hint: nothing was imported\n",
        );
    std::fs::write(home.dir.path().join("g.json"), "[]").unwrap();
    other_db(&home)
        .args(["import", "g.json"])
        .assert()
        .code(1)
        .stderr(predicates::str::starts_with("error: g.json: .: "));
    other_db(&home)
        .args(["import", "missing.json"])
        .assert()
        .code(1)
        .stderr(predicates::str::starts_with(
            "error: cannot read missing.json",
        ));
}

#[test]
fn import_then_undo() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    home.fdo()
        .current_dir(home.dir.path())
        .args(["export", "-o", "a.json"])
        .assert()
        .success();
    other_db(&home)
        .args(["import", "a.json"])
        .assert()
        .success();
    other_db(&home)
        .arg("undo")
        .assert()
        .success()
        .stdout("undid: import a.json\n");
    other_db(&home)
        .arg("list")
        .assert()
        .success()
        .stderr("no tasks\n");
}

#[test]
fn export_writes_through_a_symlink() {
    let home = Home::new();
    home.fdo().args(["add", "a"]).assert().success();
    let synced = home.dir.path().join("synced");
    std::fs::create_dir(&synced).unwrap();
    let real = synced.join("ferrodo.json");
    let link = home.dir.path().join("backup.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    home.fdo()
        .args(["export", "-o", link.to_str().unwrap()])
        .assert()
        .success();
    assert!(
        link.symlink_metadata().unwrap().is_symlink(),
        "the link was replaced"
    );
    let file: ExportFile = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
    assert_eq!(file.tasks.len(), 1);
}

#[test]
fn non_utf8_file() {
    let home = Home::new();
    std::fs::write(home.dir.path().join("f.json"), b"{\"format\": \"\xff\"}").unwrap();
    other_db(&home)
        .args(["import", "f.json"])
        .assert()
        .code(1)
        .stderr("error: f.json: .: not UTF-8 text\nhint: nothing was imported\n");
}
