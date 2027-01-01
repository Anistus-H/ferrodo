//! `n`: the selected task's notes in the user's editor (spec §10.2). The
//! loop steps aside from the terminal while the editor runs; this reads the
//! notes before and saves them after, as one undoable edit.

use std::io;

use crate::cli::editor::Draft;
use crate::cli::output::edited;
use crate::error::Result;
use crate::model::ShortId;
use crate::service::{EditOptions, TaskService};
use crate::tui::app::{App, Message};

/// What the editor gave back: new notes, `None` when saved unchanged, or
/// the editor's error.
pub(crate) type Edited = Result<Option<Draft>>;

/// Opens task `id`'s notes with `editor` and saves what comes back. Every
/// outcome is a message (unchanged, saved, the editor failed, saving
/// failed); only a terminal error from `editor` stops the TUI.
///
/// # Errors
///
/// The terminal errors `editor` returns (leaving or re-entering the
/// full-screen mode).
pub(crate) fn edit_notes(
    app: &mut App,
    service: &mut TaskService,
    id: ShortId,
    editor: &mut dyn FnMut(&str, &str) -> io::Result<Edited>,
) -> io::Result<()> {
    let current = match service.show(id) {
        Ok(detail) => detail.task.notes.unwrap_or_default(),
        Err(err) => {
            app.message = Some(Message::error(&err));
            return Ok(());
        }
    };
    let result = editor(&current, &id.get().to_string())?;
    app.message = Some(saved(app, service, id, result));
    Ok(())
}

/// The editor's error, with its hint after ` · ` (what to fix, or where
/// the text was kept).
pub(super) fn editor_failed(err: &crate::Error) -> Message {
    let text = match err.hint() {
        Some(hint) => format!("{err} · {hint}"),
        None => err.to_string(),
    };
    Message { text, error: true }
}

/// Saves the editor's result and says how it went.
fn saved(app: &mut App, service: &mut TaskService, id: ShortId, result: Edited) -> Message {
    let draft = match result {
        Ok(None) => return Message::info("notes unchanged"),
        Ok(Some(draft)) => draft,
        // The editor's hint says what to fix (`check $VISUAL or $EDITOR`)
        // or where the notes are kept.
        Err(err) => return editor_failed(&err),
    };
    let options = EditOptions {
        notes: Some(draft.text.clone()),
        ..EditOptions::default()
    };
    match service.edit(id, "", options) {
        Ok(report) => {
            if let Err(err) = app.reload(service) {
                return Message::error(&err);
            }
            if report.changed {
                Message::info(format!("{}{}", edited(&report), app.undo_hint()))
            } else {
                Message::info(edited(&report))
            }
        }
        // Keep what the user wrote.
        Err(err) => {
            let mut text = err.to_string();
            if let Some(path) = draft.keep() {
                text = format!("{text} · your notes are saved in {}", path.display());
            }
            Message { text, error: true }
        }
    }
}
