//! The TUI's look and layout settings in `[ui]`, and the colour overrides
//! in `[colors]` (spec D31, §12). Plain values: the TUI turns them into its
//! theme and layout.

/// `ui.theme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeName {
    /// ferrodo dark with 24-bit colour, else `terminal`.
    Auto,
    FerrodoDark,
    FerrodoLight,
    CatppuccinMocha,
    TokyoNight,
    Terminal,
}

/// The `ui.theme` values.
pub const THEMES: [(&str, ThemeName); 6] = [
    ("auto", ThemeName::Auto),
    ("ferrodo-dark", ThemeName::FerrodoDark),
    ("ferrodo-light", ThemeName::FerrodoLight),
    ("catppuccin-mocha", ThemeName::CatppuccinMocha),
    ("tokyo-night", ThemeName::TokyoNight),
    ("terminal", ThemeName::Terminal),
];

/// `ui.accent`: one of [`ACCENT_NAMES`] (each has a shade for dark and for
/// light themes) or a colour of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Named(&'static str),
    Rgb(u8, u8, u8),
}

/// The named accents.
pub const ACCENT_NAMES: [&str; 8] = [
    "steel-blue",
    "teal",
    "emerald",
    "violet",
    "rose",
    "amber",
    "ice",
    "orange",
];

/// `ui.borders`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    Rounded,
    Plain,
    Thick,
    Double,
    /// Solid blocks.
    Solid,
}

/// The `ui.borders` values.
pub const BORDERS: [(&str, BorderStyle); 5] = [
    ("rounded", BorderStyle::Rounded),
    ("plain", BorderStyle::Plain),
    ("thick", BorderStyle::Thick),
    ("double", BorderStyle::Double),
    ("solid", BorderStyle::Solid),
];

/// `ui.detail_pane`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailPane {
    /// Hidden below `ui.auto_detail_min_width` columns.
    Auto,
    Always,
    Never,
}

/// The `ui.detail_pane` values.
pub const DETAIL_PANES: [(&str, DetailPane); 3] = [
    ("auto", DetailPane::Auto),
    ("always", DetailPane::Always),
    ("never", DetailPane::Never),
];

/// `ui.confirm_delete`: when deleting in the TUI asks first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmDelete {
    Always,
    /// Only for a task with subtasks.
    WithSubtasks,
    Never,
}

/// The `ui.confirm_delete` values.
pub const CONFIRM_DELETES: [(&str, ConfirmDelete); 3] = [
    ("always", ConfirmDelete::Always),
    ("with-subtasks", ConfirmDelete::WithSubtasks),
    ("never", ConfirmDelete::Never),
];

/// What a `[colors]` key colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorKey {
    Background,
    /// The status bar and popups.
    Panel,
    Selection,
    Border,
    Text,
    Muted,
    Accent,
    Overdue,
    Today,
    PriorityHigh,
    PriorityMed,
    PriorityLow,
    Project,
    Tag,
    Success,
    Error,
}

impl ColorKey {
    /// Every key, in the order the docs list them.
    pub const ALL: [ColorKey; 16] = [
        ColorKey::Background,
        ColorKey::Panel,
        ColorKey::Selection,
        ColorKey::Border,
        ColorKey::Text,
        ColorKey::Muted,
        ColorKey::Accent,
        ColorKey::Overdue,
        ColorKey::Today,
        ColorKey::PriorityHigh,
        ColorKey::PriorityMed,
        ColorKey::PriorityLow,
        ColorKey::Project,
        ColorKey::Tag,
        ColorKey::Success,
        ColorKey::Error,
    ];

    /// The key's name in `[colors]`.
    #[must_use]
    pub fn name(self) -> &'static str {
        COLOR_NAMES[self as usize]
    }
}

/// The `[colors]` keys, in [`ColorKey::ALL`] order.
pub const COLOR_NAMES: [&str; 16] = [
    "background",
    "panel",
    "selection",
    "border",
    "text",
    "muted",
    "accent",
    "overdue",
    "today",
    "priority_high",
    "priority_med",
    "priority_low",
    "project",
    "tag",
    "success",
    "error",
];

/// A colour: one of the terminal's 16 (0 to 15, as [`ANSI_NAMES`]) or
/// 24-bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorValue {
    Ansi(u8),
    Rgb(u8, u8, u8),
}

/// The 16 colour names and their numbers (`gray` is bright black).
pub const ANSI_NAMES: [(&str, u8); 17] = [
    ("black", 0),
    ("red", 1),
    ("green", 2),
    ("yellow", 3),
    ("blue", 4),
    ("magenta", 5),
    ("cyan", 6),
    ("white", 7),
    ("gray", 8),
    ("bright-black", 8),
    ("bright-red", 9),
    ("bright-green", 10),
    ("bright-yellow", 11),
    ("bright-blue", 12),
    ("bright-magenta", 13),
    ("bright-cyan", 14),
    ("bright-white", 15),
];

/// A colour name or `#rrggbb` (any case).
#[must_use]
pub fn parse_color(text: &str) -> Option<ColorValue> {
    if let Some((_, n)) = ANSI_NAMES.iter().find(|(name, _)| *name == text) {
        return Some(ColorValue::Ansi(*n));
    }
    parse_rgb(text).map(|(r, g, b)| ColorValue::Rgb(r, g, b))
}

/// `#rrggbb` (any case) as its three parts.
#[must_use]
pub fn parse_rgb(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some((part(0)?, part(2)?, part(4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse() {
        assert_eq!(parse_color("red"), Some(ColorValue::Ansi(1)));
        assert_eq!(parse_color("gray"), Some(ColorValue::Ansi(8)));
        assert_eq!(parse_color("bright-white"), Some(ColorValue::Ansi(15)));
        assert_eq!(
            parse_color("#5CC489"),
            Some(ColorValue::Rgb(0x5c, 0xc4, 0x89))
        );
        for bad in [
            "", "Red", "#12345", "#1234567", "#gggggg", "5cc489", "#+1+2+3",
        ] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }

    #[test]
    fn color_names_follow_the_keys() {
        for (key, name) in ColorKey::ALL.iter().zip(COLOR_NAMES) {
            assert_eq!(key.name(), name);
        }
    }
}
