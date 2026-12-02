//! Shared helpers for the integration tests.

use std::path::PathBuf;

use assert_cmd::Command;
use tempfile::TempDir;

/// Fri 2026-10-09, 10:00 UTC.
pub const NOW: &str = "2026-10-09T10:00:00Z";

/// A temporary home for one test: its database lives inside.
pub struct Home {
    pub dir: TempDir,
}

impl Home {
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// The test's database file.
    pub fn db(&self) -> PathBuf {
        self.dir.path().join("ferrodo.db")
    }

    /// `fdo` with this home's database, a fixed clock and UTC, and no
    /// outside settings leaking in.
    pub fn fdo(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fdo"));
        cmd.env("FERRODO_DB", self.db())
            .env("FERRODO_NOW", NOW)
            .env("TZ", "UTC")
            .env("HOME", self.dir.path())
            .env_remove("XDG_DATA_HOME");
        cmd
    }
}
