//! What a key asks for (spec §4.3): the key table turns key presses into
//! these, and `update` carries them out.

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
    /// No key within 250 ms: check for changes from other processes.
    Tick,
    /// The terminal's new width and height.
    Resize(u16, u16),
}

/// What the loop must do after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    Quit,
}
