//! Every color fdo prints, in one place. Callers name what a piece of text
//! is (a [`Role`]); [`code`] alone decides how it looks. Only the 16
//! terminal colors plus bold, dim and strikethrough, so the output follows
//! the user's theme.

/// What a piece of text is, for coloring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// No color.
    Plain,
    /// A table's header row.
    Header,
    /// `!!!`
    PriorityHigh,
    /// `!!`
    PriorityMed,
    /// `!`
    PriorityLow,
    /// A due date before today.
    Overdue,
    /// A due date of today.
    DueToday,
    /// A project name.
    Project,
    /// Tags.
    Tag,
    /// A row listed only because a subtask matches.
    Context,
    /// A cell of a row in the done view.
    Done,
    /// A title in the done view.
    DoneTitle,
    /// The title line of `fdo show`.
    Title,
    /// A field label of `fdo show`.
    Label,
    /// `added`, `completed`, `reopened`.
    Success,
    /// `deleted`.
    Removed,
    /// `undid:`.
    Muted,
    /// The summary line under a listing.
    Summary,
    /// `error:`.
    ErrorLabel,
    /// `hint:`.
    HintLabel,
}

/// The ANSI SGR code a role is printed with, or `None` for plain text.
pub(crate) fn code(role: Role) -> Option<&'static str> {
    Some(match role {
        Role::Plain => return None,
        Role::Header | Role::Title => "1",
        Role::PriorityHigh | Role::Overdue => "31",
        Role::PriorityMed | Role::DueToday | Role::Removed => "33",
        Role::PriorityLow
        | Role::Context
        | Role::Done
        | Role::Label
        | Role::Muted
        | Role::Summary => "2",
        Role::Project => "34",
        Role::Tag => "35",
        Role::DoneTitle => "2;9",
        Role::Success => "32",
        Role::ErrorLabel => "1;31",
        Role::HintLabel => "36",
    })
}

/// `text` wrapped in its role's ANSI codes when `color` is on; plain when
/// off, when empty, or for [`Role::Plain`].
pub(crate) fn paint(text: &str, role: Role, color: bool) -> String {
    match code(role) {
        Some(code) if color && !text.is_empty() => format!("\x1b[{code}m{text}\x1b[0m"),
        _ => text.to_string(),
    }
}

/// A success message with its leading verb colored: `added`, `completed`
/// and `reopened` green, `deleted` yellow, `undid:` dim. Other lines are
/// returned as they are.
pub(crate) fn verb(line: &str, color: bool) -> String {
    const VERBS: [(&str, Role); 5] = [
        ("added", Role::Success),
        ("completed", Role::Success),
        ("reopened", Role::Success),
        ("deleted", Role::Removed),
        ("undid:", Role::Muted),
    ];
    for (word, role) in VERBS {
        if let Some(rest) = line.strip_prefix(word)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return format!("{}{rest}", paint(word, role, color));
        }
    }
    line.to_string()
}

/// An error report (see [`Error::report`](crate::Error::report)) with its
/// `error:` label bold red and a `hint:` label cyan.
pub(crate) fn error_report(report: &str, color: bool) -> String {
    report
        .split('\n')
        .map(|line| {
            for (label, role) in [("error:", Role::ErrorLabel), ("hint:", Role::HintLabel)] {
                if let Some(rest) = line.strip_prefix(label) {
                    return format!("{}{rest}", paint(label, role, color));
                }
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_has_its_code() {
        let table = [
            (Role::Plain, None),
            (Role::Header, Some("1")),
            (Role::PriorityHigh, Some("31")),
            (Role::PriorityMed, Some("33")),
            (Role::PriorityLow, Some("2")),
            (Role::Overdue, Some("31")),
            (Role::DueToday, Some("33")),
            (Role::Project, Some("34")),
            (Role::Tag, Some("35")),
            (Role::Context, Some("2")),
            (Role::Done, Some("2")),
            (Role::DoneTitle, Some("2;9")),
            (Role::Title, Some("1")),
            (Role::Label, Some("2")),
            (Role::Success, Some("32")),
            (Role::Removed, Some("33")),
            (Role::Muted, Some("2")),
            (Role::Summary, Some("2")),
            (Role::ErrorLabel, Some("1;31")),
            (Role::HintLabel, Some("36")),
        ];
        for (role, expected) in table {
            assert_eq!(code(role), expected, "{role:?}");
        }
    }

    #[test]
    fn paint_wraps_only_when_color_is_on() {
        assert_eq!(paint("x", Role::Project, true), "\x1b[34mx\x1b[0m");
        assert_eq!(paint("x", Role::Project, false), "x");
        assert_eq!(paint("", Role::Project, true), "");
        assert_eq!(paint("x", Role::Plain, true), "x");
    }

    #[test]
    fn verb_paints_known_leading_words() {
        assert_eq!(verb("added 1: x", true), "\x1b[32madded\x1b[0m 1: x");
        assert_eq!(verb("completed 4", true), "\x1b[32mcompleted\x1b[0m 4");
        assert_eq!(verb("reopened 4", true), "\x1b[32mreopened\x1b[0m 4");
        assert_eq!(verb("deleted 6", true), "\x1b[33mdeleted\x1b[0m 6");
        assert_eq!(
            verb("undid: delete 6", true),
            "\x1b[2mundid:\x1b[0m delete 6"
        );
        assert_eq!(verb("12 unchanged", true), "12 unchanged");
        assert_eq!(verb("addedx", true), "addedx");
        assert_eq!(verb("added 1: x", false), "added 1: x");
    }

    #[test]
    fn error_report_paints_labels() {
        assert_eq!(
            error_report("error: x\nhint: y", true),
            "\x1b[1;31merror:\x1b[0m x\n\x1b[36mhint:\x1b[0m y"
        );
        assert_eq!(error_report("error: x", true), "\x1b[1;31merror:\x1b[0m x");
        assert_eq!(
            error_report("error: x\nhint: y", false),
            "error: x\nhint: y"
        );
    }
}
