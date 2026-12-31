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
