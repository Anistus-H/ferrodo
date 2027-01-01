//! The user's editor, for writing notes (spec §10.2).
//!
//! The editor is `general.editor` from the config file, else `$VISUAL`, else
//! `$EDITOR`, else `nano` or `vi` from `PATH` (blank settings count as unset).
//! It runs through `sh -c` as git runs it, so a setting with arguments
//! (`code --wait`) or a quoted path works. It edits a temporary file that
//! only the user can read, named like `fdo-12-x7k2.md`.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempPath;

use crate::error::{Error, Result};

/// Notes written in the editor, and the file they were written in.
#[derive(Debug)]
pub(crate) struct Draft {
    /// The text, with trailing whitespace and newlines trimmed.
    pub text: String,
    /// The temporary file; deleted when the draft is dropped.
    file: Option<TempPath>,
}

impl Draft {
    /// A draft with no file behind it (for tests).
    #[cfg(test)]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            file: None,
        }
    }

    /// The file the notes were written in, while it exists.
    #[cfg(test)]
    pub fn path(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Keeps the file instead of deleting it, so the text isn't lost when
    /// saving it failed; returns where it is.
    pub fn keep(self) -> Option<PathBuf> {
        self.file?.keep().ok()
    }
}

/// Something that lets the user edit text.
pub(crate) trait NoteEditor {
    /// Opens `initial` for editing; `name` goes in the file name (`12`,
    /// `new`). `Ok(None)` when the file was saved unchanged.
    ///
    /// # Errors
    ///
    /// [`Error::Editor`] when no editor is found, it can't be started, it
    /// exits with an error, or the result isn't UTF-8; [`Error::Io`] when
    /// the temporary file can't be written or read.
    fn edit(&self, initial: &str, name: &str) -> Result<Option<Draft>>;
}

/// The user's editor, run through `sh -c`.
#[derive(Debug, Clone)]
pub(crate) struct ShellEditor {
    source: Source,
}

/// Where the editor command comes from.
#[derive(Debug, Clone)]
enum Source {
    /// Chosen from the config and these variables when needed.
    Env {
        /// `general.editor` and the config file it is set in.
        configured: Option<(String, PathBuf)>,
        visual: Option<OsString>,
        editor: Option<OsString>,
        path: Option<OsString>,
    },
    /// A fixed command (tests).
    #[cfg(test)]
    Command(String),
}

impl ShellEditor {
    /// The editor from `configured` (`general.editor` and the config file),
    /// `$VISUAL`, `$EDITOR` and `PATH`, chosen only when it is needed.
    pub fn from_env(configured: Option<(String, PathBuf)>) -> Self {
        Self {
            source: Source::Env {
                configured,
                visual: std::env::var_os("VISUAL"),
                editor: std::env::var_os("EDITOR"),
                path: std::env::var_os("PATH"),
            },
        }
    }

    /// A fixed editor command.
    #[cfg(test)]
    pub fn with_command(command: &str) -> Self {
        Self {
            source: Source::Command(command.to_string()),
        }
    }

    /// The command, and the hint to give when it can't be run.
    fn command(&self) -> Result<(String, String)> {
        match &self.source {
            Source::Env {
                configured,
                visual,
                editor,
                path,
            } => resolve(
                configured
                    .as_ref()
                    .map(|(command, file)| (command.as_str(), file.as_path())),
                visual.as_deref(),
                editor.as_deref(),
                path.as_deref(),
            ),
            #[cfg(test)]
            Source::Command(command) => Ok((command.clone(), VARIABLES_HINT.to_string())),
        }
    }
}

/// The hint when the editor came from `$VISUAL`, `$EDITOR` or `PATH`.
const VARIABLES_HINT: &str = "check $VISUAL or $EDITOR";

/// The editor command and the hint for when it can't be run: `configured`
/// (`general.editor` and its config file), else the first non-blank of
/// `visual` and `editor`, else `nano` or `vi` if one is an executable file in
/// a `path` directory. (The config never holds a blank editor.)
///
/// # Errors
///
/// [`Error::Editor`] when there is none, or a variable isn't UTF-8.
pub(crate) fn resolve(
    configured: Option<(&str, &Path)>,
    visual: Option<&OsStr>,
    editor: Option<&OsStr>,
    path: Option<&OsStr>,
) -> Result<(String, String)> {
    if let Some((command, file)) = configured {
        let hint = format!("check general.editor in {}", file.display());
        return Ok((command.to_string(), hint));
    }
    let blank = |value: &OsStr| value.to_str().is_some_and(|text| text.trim().is_empty());
    for (var, value) in [("$VISUAL", visual), ("$EDITOR", editor)] {
        if let Some(value) = value.filter(|value| !blank(value)) {
            let command = value.to_str().ok_or(Error::Editor {
                reason: format!("{var} is not valid UTF-8"),
                hint: Some(VARIABLES_HINT.to_string()),
            })?;
            return Ok((command.to_string(), VARIABLES_HINT.to_string()));
        }
    }
    let dirs: Vec<PathBuf> = path
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    ["nano", "vi"]
        .into_iter()
        .find(|name| dirs.iter().any(|dir| is_executable(&dir.join(name))))
        .map(|name| (name.to_string(), VARIABLES_HINT.to_string()))
        .ok_or(Error::Editor {
            reason: "no editor found".to_string(),
            hint: Some("set general.editor in the config, or $VISUAL or $EDITOR".to_string()),
        })
}

/// Whether `path` is a regular file someone may execute.
fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

impl ShellEditor {
    /// Opens the file at `path` itself in the editor (the config file).
    ///
    /// # Errors
    ///
    /// [`Error::Editor`] when no editor is found, it can't be started or it
    /// exits with an error.
    pub(crate) fn edit_file(&self, path: &Path) -> Result<()> {
        let (command, hint) = self.command()?;
        // Edited in place, so a save before the error stands.
        run(&command, &hint, path, "the file may have been saved")
    }
}

/// Runs `command` on the file at `path`, through `sh -c`; `after_error`
/// says what became of the file when the editor fails.
fn run(command: &str, hint: &str, path: &Path, after_error: &str) -> Result<()> {
    let cannot_run = || Error::Editor {
        reason: format!("cannot run the editor \"{command}\""),
        hint: Some(hint.to_string()),
    };
    // `"$@"` passes the file as one argument, after whatever arguments
    // the command itself has.
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{command} \"$@\""))
        .arg("sh")
        .arg(path)
        .status()
        .map_err(|_| cannot_run())?;
    match status.code() {
        Some(0) => Ok(()),
        // The shell's "not executable" and "not found".
        Some(126 | 127) => Err(cannot_run()),
        _ => Err(Error::Editor {
            reason: format!("the editor exited with an error; {after_error}"),
            hint: None,
        }),
    }
}

impl NoteEditor for ShellEditor {
    fn edit(&self, initial: &str, name: &str) -> Result<Option<Draft>> {
        let (command, hint) = self.command()?;
        // Editors expect a final newline; written back unchanged, it is not
        // a change.
        let written = if initial.is_empty() {
            String::new()
        } else {
            format!("{initial}\n")
        };
        let file = create(name, &written).map_err(|source| Error::Io {
            context: "cannot create a temporary file for the notes".to_string(),
            source,
        })?;
        run(&command, &hint, &file, "nothing was changed")?;
        // Read by path: many editors save by replacing the file.
        let bytes = std::fs::read(&*file).map_err(|source| Error::Io {
            context: "cannot read the notes file".to_string(),
            source,
        })?;
        if bytes == written.as_bytes() {
            return Ok(None);
        }
        let Ok(text) = String::from_utf8(bytes) else {
            // Keep what the user typed; they can fix the encoding.
            let kept = file.keep().ok();
            return Err(Error::Editor {
                reason: "the notes are not valid UTF-8; nothing was changed".to_string(),
                hint: kept.map(|path| format!("your notes are saved in {}", path.display())),
            });
        };
        Ok(Some(Draft {
            text: text.trim_end().to_string(),
            file: Some(file),
        }))
    }
}

/// A new temporary file `fdo-<name>-<random>.md` (mode 0600) holding `text`,
/// closed so the editor can open it.
fn create(name: &str, text: &str) -> std::io::Result<TempPath> {
    let mut file = tempfile::Builder::new()
        .prefix(&format!("fdo-{name}-"))
        .suffix(".md")
        .tempfile()?;
    file.write_all(text.as_bytes())?;
    file.flush()?;
    Ok(file.into_temp_path())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn edited(command: &str, initial: &str) -> Result<Option<Draft>> {
        ShellEditor::with_command(command).edit(initial, "12")
    }

    fn text(command: &str, initial: &str) -> String {
        edited(command, initial)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
            .unwrap_or_else(|| panic!("{command}: unchanged"))
            .text
    }

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    /// The command [`resolve`] picks.
    fn command(
        configured: Option<(&str, &Path)>,
        visual: Option<&OsStr>,
        editor: Option<&OsStr>,
        path: Option<&OsStr>,
    ) -> String {
        resolve(configured, visual, editor, path).unwrap().0
    }

    #[test]
    fn config_editor_wins() {
        let config = Path::new("/x/config.toml");
        assert_eq!(
            resolve(Some(("code --wait", config)), Some(os("vim")), None, None).unwrap(),
            (
                "code --wait".to_string(),
                "check general.editor in /x/config.toml".to_string()
            )
        );
        assert_eq!(
            resolve(None, Some(os("vim")), None, None).unwrap(),
            ("vim".to_string(), "check $VISUAL or $EDITOR".to_string())
        );
    }

    #[test]
    fn blank_variables_are_skipped() {
        assert_eq!(
            command(None, Some(os("  ")), Some(os("nano")), None),
            "nano"
        );
        assert_eq!(command(None, Some(os("\t")), Some(os("vim")), None), "vim");
    }

    #[test]
    fn hint_names_the_source() {
        let configured = ShellEditor::from_env(Some((
            "/nonexistent/editor".to_string(),
            PathBuf::from("/x/config.toml"),
        )));
        let err = configured.edit("", "12").unwrap_err();
        assert_eq!(
            err.to_string(),
            "cannot run the editor \"/nonexistent/editor\""
        );
        assert_eq!(err.hint(), Some("check general.editor in /x/config.toml"));
        let from_visual = ShellEditor {
            source: Source::Env {
                configured: None,
                visual: Some("/nonexistent/editor".into()),
                editor: None,
                path: None,
            },
        };
        let err = from_visual.edit("", "12").unwrap_err();
        assert_eq!(err.hint(), Some("check $VISUAL or $EDITOR"));
    }

    /// An executable (or not) file `name` in `dir`.
    fn program(dir: &Path, name: &str, mode: u32) {
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn resolution_order() {
        let empty = tempfile::tempdir().unwrap();
        let path = empty.path().as_os_str();
        assert_eq!(
            command(None, Some(os("code --wait")), Some(os("vim")), None),
            "code --wait"
        );
        assert_eq!(command(None, Some(os("")), Some(os("vim")), None), "vim");
        assert_eq!(command(None, None, Some(os("vim")), None), "vim");
        for (visual, editor) in [(None, None), (Some(os("")), Some(os("")))] {
            let err = resolve(None, visual, editor, Some(path)).unwrap_err();
            assert_eq!(err.to_string(), "no editor found");
            assert_eq!(
                err.hint(),
                Some("set general.editor in the config, or $VISUAL or $EDITOR")
            );
            assert_eq!(err.exit_code(), 1);
        }
    }

    #[test]
    fn fallback_finds_nano_then_vi() {
        let dir = tempfile::tempdir().unwrap();
        let path = Some(dir.path().as_os_str());
        program(dir.path(), "nano", 0o644);
        program(dir.path(), "vi", 0o755);
        assert_eq!(command(None, None, None, path), "vi");
        program(dir.path(), "nano", 0o755);
        assert_eq!(command(None, None, None, path), "nano");
    }

    #[test]
    fn saves_trimmed_text() {
        assert_eq!(
            text(r"printf '\n  hello\n\n  world  \n\n' >", ""),
            "\n  hello\n\n  world"
        );
    }

    #[test]
    fn an_unchanged_file_is_unchanged() {
        assert!(edited("true", "notes").unwrap().is_none());
        assert!(edited("true", "").unwrap().is_none());
    }

    #[test]
    fn the_file_holds_the_current_notes() {
        assert_eq!(text("sed -i 's/old/new/'", "old notes"), "new notes");
    }

    #[test]
    fn an_editor_with_arguments() {
        assert_eq!(text(r#"sh -c 'printf "%s" "$0" > "$1"' hi"#, ""), "hi");
    }

    #[test]
    fn an_editor_that_replaces_the_file() {
        assert_eq!(
            text(
                r#"sh -c 'printf new > "$1.tmp" && mv "$1.tmp" "$1"' sh"#,
                "old"
            ),
            "new"
        );
    }

    #[test]
    fn file_name_and_mode() {
        let shown = text(
            r#"sh -c 'printf "%s %s" "$(basename "$1")" "$(stat -c %a "$1")" > "$1"' sh"#,
            "",
        );
        assert!(shown.starts_with("fdo-12-"), "{shown}");
        assert!(shown.ends_with(".md 600"), "{shown}");
    }

    #[test]
    fn a_failed_edit_of_a_file_may_have_saved_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "x").unwrap();
        let err = ShellEditor::with_command("false")
            .edit_file(&file)
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "the editor exited with an error; the file may have been saved"
        );
    }

    #[test]
    fn editor_failure() {
        let err = edited("false", "notes").unwrap_err();
        assert_eq!(
            err.to_string(),
            "the editor exited with an error; nothing was changed"
        );
        assert_eq!(err.exit_code(), 1);
    }

    #[test]
    fn a_missing_editor() {
        let err = edited("no-such-editor-fdo", "").unwrap_err();
        assert_eq!(
            err.to_string(),
            "cannot run the editor \"no-such-editor-fdo\""
        );
        assert_eq!(err.hint(), Some("check $VISUAL or $EDITOR"));
        assert_eq!(err.exit_code(), 1);
    }

    #[test]
    fn invalid_utf8() {
        let err = edited(r"printf '\377' >", "").unwrap_err();
        assert_eq!(
            err.to_string(),
            "the notes are not valid UTF-8; nothing was changed"
        );
    }

    #[test]
    fn invalid_utf8_keeps_the_file() {
        let err = edited(r"printf 'long typing \377' >", "").unwrap_err();
        let hint = err.hint().unwrap_or_else(|| panic!("no hint: {err}"));
        let path = hint
            .strip_prefix("your notes are saved in ")
            .unwrap_or_else(|| panic!("{hint}"));
        assert_eq!(std::fs::read(path).unwrap(), b"long typing \xff");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn drafts_are_deleted_unless_kept() {
        let draft = edited("printf gone >", "").unwrap().unwrap();
        let path = draft.path().unwrap().to_path_buf();
        assert!(path.exists());
        drop(draft);
        assert!(!path.exists());

        let draft = edited("printf kept >", "").unwrap().unwrap();
        let kept = draft.keep().unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "kept");
        std::fs::remove_file(kept).unwrap();
        assert_eq!(Draft::new("x").keep(), None);
    }
}
