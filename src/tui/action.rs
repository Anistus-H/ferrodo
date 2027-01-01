//! What a key asks for (spec §4.3): the key table turns key presses into
//! these, and `update` carries them out.

use ratatui::crossterm::event::KeyEvent;

use crate::model::ShortId;

/// One thing the user or the loop asks the TUI to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    MoveDown,
    MoveUp,
    Top,
    Bottom,
    HalfPageDown,
    HalfPageUp,
    FocusLeft,
    FocusRight,
    FocusNext,
    FocusPrev,
    /// `enter`: open the sidebar's view, or fold a parent.
    Select,
    /// `1`…`5`: Today, Upcoming, Inbox, All, Done.
    OpenView(usize),
    PickProject,
    PickTag,
    ShowDone,
    GroupByProject,
    ShowTags,
    ToggleSidebar,
    ToggleDetail,
    Help,
    Quit,
    /// Close the help or the picker.
    Cancel,
    PickerInput(char),
    PickerBackspace,
    PickerUp,
    PickerDown,
    PickerOpen,
    /// `x`: complete the selected task, or reopen a done one.
    ToggleDone,
    /// `a`: the add box, pre-filled with the view's context.
    Add,
    /// `A`: the add box for a subtask of the selected task (or its parent).
    AddSubtask,
    /// `e`: the edit box, pre-filled with the task's line.
    Edit,
    /// `n`: the task's notes in the editor.
    EditNotes,
    /// `d d`
    Delete,
    /// `p`: none → low → med → high → none.
    CyclePriority,
    /// `>`: under the nearest top-level task above.
    Indent,
    /// `<`: out of its parent.
    Outdent,
    Undo,
    /// `/`: edit the search.
    Search,
    /// `esc` outside the boxes: drop the search.
    ClearSearch,
    /// A key for the add / edit box or the search line.
    InputKey(KeyEvent),
    /// `y` or `enter` in a confirmation.
    ConfirmYes,
    /// `,`: the config file in the editor, applied on return.
    EditConfig,
    /// No key within 250 ms: check for changes from other processes.
    Tick,
    /// The terminal's new width and height.
    Resize(u16, u16),
}

/// What the loop must do after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    Quit,
    /// Step aside from the terminal and open this task's notes in the
    /// editor.
    EditNotes(ShortId),
    /// Step aside, open the config file in the editor, then apply it.
    EditConfig,
}
