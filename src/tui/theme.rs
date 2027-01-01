//! The TUI's colour themes (spec D31): four 24-bit themes with their own
//! background, and `terminal`, the 16-colour look that follows the
//! terminal's own theme.

use std::ffi::OsStr;

use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::BorderType;

use crate::cli::style::Role;
use crate::config::{Accent, BorderStyle, ColorKey, ColorValue, Config, ThemeName};

/// What the terminal can show, decided at start-up: colour at all
/// (`NO_COLOR`, `--color`), and 24-bit colour (`COLORTERM`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    pub colored: bool,
    pub truecolor: bool,
}

/// The named accents' shades: (name, on dark themes, on light themes).
const ACCENTS: [(&str, u32, u32); 8] = [
    ("steel-blue", 0x6c_9fd8, 0x2f_64a8),
    ("teal", 0x4f_b8b0, 0x1c_7f78),
    ("emerald", 0x5c_c489, 0x23_804d),
    ("violet", 0xa7_8bfa, 0x6d_4fc9),
    ("rose", 0xf0_7a9a, 0xc0_3a62),
    ("amber", 0xe6_b450, 0x9a_6700),
    ("ice", 0x8f_d3f0, 0x1f_7aa8),
    ("orange", 0xe0_7a3f, 0xc2_541c),
];

/// A TUI theme: what each [`Role`] looks like, plus the colours of the
/// screen itself. Modern themes paint a background and use rounded boxes
/// and symbols; `terminal` keeps the terminal's own colours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Theme {
    pub name: &'static str,
    /// 24-bit colours, a background, rounded boxes and `●` `○` `✓`.
    pub modern: bool,
    /// `false` draws no colour at all (`NO_COLOR`, `--color never`).
    pub colored: bool,
    pub borders: BorderType,
    /// The screen's background.
    pub bg: Color,
    /// The status bar's and popups' background.
    pub surface: Color,
    /// The selected row's background.
    pub sel: Color,
    /// An unfocused pane's border.
    pub border: Color,
    pub text: Color,
    /// Secondary text (labels, context rows, done rows).
    pub muted: Color,
    /// Low priority.
    pub low: Color,
    /// The focused border and title, the selection marker, the mode block.
    pub accent: Color,
    /// Text on an accent-coloured block.
    pub on_accent: Color,
    pub red: Color,
    pub yellow: Color,
    pub green: Color,
    pub blue: Color,
    pub magenta: Color,
    pub cyan: Color,
    /// `[colors]`: what replaces the theme's colours.
    pub overrides: Vec<(ColorKey, Color)>,
}

/// `0xrrggbb` as a colour.
const fn rgb(hex: u32) -> Color {
    let [_, r, g, b] = hex.to_be_bytes();
    Color::Rgb(r, g, b)
}

/// The palette of a modern theme, in [`Theme`] field order from `bg`.
struct Palette([u32; 15]);

impl Theme {
    fn modern(name: &'static str, p: &Palette) -> Self {
        let c = |i: usize| rgb(p.0[i]);
        Self {
            name,
            modern: true,
            colored: true,
            borders: BorderType::Rounded,
            bg: c(0),
            surface: c(1),
            sel: c(2),
            border: c(3),
            text: c(4),
            muted: c(5),
            low: c(6),
            accent: c(7),
            on_accent: c(8),
            red: c(9),
            yellow: c(10),
            green: c(11),
            blue: c(12),
            magenta: c(13),
            cyan: c(14),
            overrides: Vec::new(),
        }
    }

    /// The theme the config asks for, on a terminal that can show `look`:
    /// no colour at all without colour; `auto` is ferrodo dark with 24-bit
    /// colour, else `terminal`; a named theme is used as asked. Then the
    /// accent, borders and `[colors]`.
    pub(crate) fn build(config: &Config, look: Look) -> Self {
        let mut theme = if look.colored {
            match config.theme {
                ThemeName::Auto if look.truecolor => Self::ferrodo_dark(),
                ThemeName::Auto | ThemeName::Terminal => Self::terminal(),
                ThemeName::FerrodoDark => Self::ferrodo_dark(),
                ThemeName::FerrodoLight => Self::ferrodo_light(),
                ThemeName::CatppuccinMocha => Self::catppuccin_mocha(),
                ThemeName::TokyoNight => Self::tokyo_night(),
            }
        } else {
            Self::monochrome()
        };
        if let Some(borders) = config.borders {
            theme.borders = match borders {
                BorderStyle::Rounded => BorderType::Rounded,
                BorderStyle::Plain => BorderType::Plain,
                BorderStyle::Thick => BorderType::Thick,
                BorderStyle::Double => BorderType::Double,
                BorderStyle::Solid => BorderType::QuadrantOutside,
            };
        }
        if !theme.colored {
            return theme;
        }
        if theme.modern
            && let Some(accent) = config.accent
        {
            let light = theme.name == "ferrodo light";
            theme.accent = match accent {
                Accent::Named(name) => ACCENTS
                    .iter()
                    .find(|(accent, _, _)| *accent == name)
                    .map_or(theme.accent, |(_, dark, bright)| {
                        rgb(if light { *bright } else { *dark })
                    }),
                Accent::Rgb(r, g, b) => Color::Rgb(r, g, b),
            };
        }
        for &(key, value) in &config.colors {
            let color = match value {
                ColorValue::Ansi(n) => Color::Indexed(n),
                ColorValue::Rgb(r, g, b) => Color::Rgb(r, g, b),
            };
            match key {
                ColorKey::Background => theme.bg = color,
                ColorKey::Panel => theme.surface = color,
                ColorKey::Selection => theme.sel = color,
                ColorKey::Border => theme.border = color,
                ColorKey::Text => theme.text = color,
                ColorKey::Muted => theme.muted = color,
                ColorKey::Accent => theme.accent = color,
                _ => {}
            }
            theme.overrides.push((key, color));
        }
        theme
    }

    /// Whether panes share border lines (the `terminal` look with plain
    /// borders) rather than each having its own box.
    pub(crate) fn joined(&self) -> bool {
        !self.modern && self.borders == BorderType::Plain
    }

    /// The `[colors]` colour for `key`, if set.
    fn over(&self, key: ColorKey) -> Option<Color> {
        self.overrides
            .iter()
            .rev()
            .find(|(k, _)| *k == key)
            .map(|(_, color)| *color)
    }

    /// The default: graphite with a steel-blue accent.
    pub(crate) fn ferrodo_dark() -> Self {
        Self::modern(
            "ferrodo dark",
            &Palette([
                0x17_181b, 0x1f_2024, 0x2b_2d33, 0x34_363d, 0xe2_e4e8, 0x7b_808b, 0x8c_919b,
                0x6c_9fd8, 0x17_181b, 0xe8_625a, 0xe9_b85c, 0x93_c36f, 0x72_a7dc, 0xc9_8bc4,
                0x63_b8b3,
            ]),
        )
    }

    pub(crate) fn ferrodo_light() -> Self {
        Self::modern(
            "ferrodo light",
            &Palette([
                0xf6_f7f9, 0xea_ecf0, 0xdd_e2ea, 0xcd_d2da, 0x23_262b, 0x7a_7f89, 0x8d_929b,
                0x2f_64a8, 0xf6_f7f9, 0xc2_382d, 0xa4_6d00, 0x3f_7e2b, 0x2e_6db0, 0x98_4098,
                0x1e_7d7d,
            ]),
        )
    }

    pub(crate) fn catppuccin_mocha() -> Self {
        Self::modern(
            "Catppuccin Mocha",
            &Palette([
                0x1e_1e2e, 0x18_1825, 0x31_3244, 0x45_475a, 0xcd_d6f4, 0x7f_849c, 0x93_99b2,
                0xcb_a6f7, 0x1e_1e2e, 0xf3_8ba8, 0xf9_e2af, 0xa6_e3a1, 0x89_b4fa, 0xf5_c2e7,
                0x94_e2d5,
            ]),
        )
    }

    pub(crate) fn tokyo_night() -> Self {
        Self::modern(
            "Tokyo Night",
            &Palette([
                0x1a_1b26, 0x16_161e, 0x29_2e42, 0x3b_4261, 0xc0_caf5, 0x56_5f89, 0x73_7aa2,
                0x7a_a2f7, 0x1a_1b26, 0xf7_768e, 0xe0_af68, 0x9e_ce6a, 0x7a_a2f7, 0xbb_9af7,
                0x7d_cfff,
            ]),
        )
    }

    /// The 16 terminal colours and no background: follows the terminal's
    /// theme (the spec's original look).
    pub(crate) fn terminal() -> Self {
        Self {
            name: "terminal",
            modern: false,
            colored: true,
            borders: BorderType::Plain,
            bg: Color::Reset,
            surface: Color::Reset,
            sel: Color::Reset,
            border: Color::Reset,
            text: Color::Reset,
            muted: Color::Reset,
            low: Color::Reset,
            accent: Color::Reset,
            on_accent: Color::Reset,
            red: Color::Red,
            yellow: Color::Yellow,
            green: Color::Green,
            blue: Color::Blue,
            magenta: Color::Magenta,
            cyan: Color::Cyan,
            overrides: Vec::new(),
        }
    }

    /// `terminal` without any colour: layout, symbols and modifiers only.
    pub(crate) fn monochrome() -> Self {
        Self {
            colored: false,
            ..Self::terminal()
        }
    }

    /// The built-in themes, in `ui.theme`'s order.
    #[cfg(test)]
    pub(crate) fn all() -> [Self; 5] {
        [
            Self::ferrodo_dark(),
            Self::ferrodo_light(),
            Self::catppuccin_mocha(),
            Self::tokyo_night(),
            Self::terminal(),
        ]
    }

    /// Text in `color`, or plain when the theme draws no colour.
    pub(crate) fn fg(&self, color: Color) -> Style {
        if self.colored {
            Style::new().fg(color)
        } else {
            Style::new()
        }
    }

    /// What `role` looks like.
    pub(crate) fn role(&self, role: Role) -> Style {
        let key = match role {
            Role::Overdue => Some(ColorKey::Overdue),
            Role::DueToday => Some(ColorKey::Today),
            Role::PriorityHigh => Some(ColorKey::PriorityHigh),
            Role::PriorityMed => Some(ColorKey::PriorityMed),
            Role::PriorityLow => Some(ColorKey::PriorityLow),
            Role::Project => Some(ColorKey::Project),
            Role::Tag => Some(ColorKey::Tag),
            Role::Success => Some(ColorKey::Success),
            Role::ErrorLabel => Some(ColorKey::Error),
            _ => None,
        };
        if let Some(color) = key.and_then(|key| self.over(key)) {
            let style = self.fg(color);
            return if role == Role::ErrorLabel {
                style.add_modifier(Modifier::BOLD)
            } else {
                style
            };
        }
        match role {
            Role::Plain => Style::new(),
            Role::Header | Role::Title => Style::new().add_modifier(Modifier::BOLD),
            Role::PriorityHigh | Role::Overdue => self.fg(self.red),
            Role::PriorityMed | Role::DueToday | Role::Removed => self.fg(self.yellow),
            Role::PriorityLow if self.modern => self.fg(self.low),
            Role::PriorityLow
            | Role::Context
            | Role::Done
            | Role::Label
            | Role::Muted
            | Role::Summary => self.muted(),
            Role::Project => self.fg(self.blue),
            Role::Tag => self.fg(self.magenta),
            Role::DoneTitle => self.muted().add_modifier(Modifier::CROSSED_OUT),
            Role::Success => self.fg(self.green),
            Role::ErrorLabel => self.fg(self.red).add_modifier(Modifier::BOLD),
            Role::HintLabel => self.fg(self.cyan),
        }
    }

    /// Secondary text: the muted colour, or dim in `terminal`.
    pub(crate) fn muted(&self) -> Style {
        if let Some(color) = self.over(ColorKey::Muted) {
            self.fg(color)
        } else if self.modern {
            self.fg(self.muted)
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    /// The selected row: a tinted background, or reversed in `terminal`.
    pub(crate) fn selection(&self) -> Style {
        if let Some(color) = self.over(ColorKey::Selection).filter(|_| self.colored) {
            Style::new().bg(color)
        } else if self.modern && self.colored {
            Style::new().bg(self.sel)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    /// The focused pane's title and the selection marker: the accent
    /// colour, or bold in `terminal`.
    pub(crate) fn accent_style(&self) -> Style {
        if let Some(color) = self.over(ColorKey::Accent) {
            self.fg(color).add_modifier(Modifier::BOLD)
        } else if self.modern {
            self.fg(self.accent).add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }
}

/// Whether `COLORTERM` says the terminal shows 24-bit colour.
pub(crate) fn truecolor(colorterm: Option<&OsStr>) -> bool {
    colorterm
        .and_then(OsStr::to_str)
        .is_some_and(|v| v.contains("truecolor") || v.contains("24bit"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const ROLES: [Role; 20] = [
        Role::Plain,
        Role::Header,
        Role::PriorityHigh,
        Role::PriorityMed,
        Role::PriorityLow,
        Role::Overdue,
        Role::DueToday,
        Role::Project,
        Role::Tag,
        Role::Context,
        Role::Done,
        Role::DoneTitle,
        Role::Title,
        Role::Label,
        Role::Success,
        Role::Removed,
        Role::Muted,
        Role::Summary,
        Role::ErrorLabel,
        Role::HintLabel,
    ];

    fn look(colored: bool, truecolor: bool) -> Look {
        Look { colored, truecolor }
    }

    fn config(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    #[test]
    fn build_picks_the_theme() {
        let auto = Config::default();
        assert_eq!(Theme::build(&auto, look(true, true)).name, "ferrodo dark");
        assert_eq!(Theme::build(&auto, look(true, false)).name, "terminal");
        // A theme the user names is used even without 24-bit colour.
        let tokyo = config("[ui]\ntheme = \"tokyo-night\"");
        assert_eq!(Theme::build(&tokyo, look(true, false)).name, "Tokyo Night");
        let names = [
            ("ferrodo-dark", "ferrodo dark"),
            ("ferrodo-light", "ferrodo light"),
            ("catppuccin-mocha", "Catppuccin Mocha"),
            ("tokyo-night", "Tokyo Night"),
            ("terminal", "terminal"),
        ];
        for (setting, name) in names {
            let chosen = config(&format!("[ui]\ntheme = \"{setting}\""));
            assert_eq!(Theme::build(&chosen, look(true, true)).name, name);
        }
        // No colour wins over everything.
        let loud = config("[ui]\ntheme = \"tokyo-night\"\n[colors]\noverdue = \"red\"");
        let mono = Theme::build(&loud, look(false, true));
        assert!(!mono.colored);
        assert_eq!(mono.role(Role::Overdue).fg, None);
    }

    #[test]
    fn named_accent_uses_the_themes_shade() {
        let dark = config("[ui]\naccent = \"teal\"");
        assert_eq!(
            Theme::build(&dark, look(true, true)).accent,
            Color::Rgb(0x4f, 0xb8, 0xb0)
        );
        let light = config("[ui]\ntheme = \"ferrodo-light\"\naccent = \"teal\"");
        assert_eq!(
            Theme::build(&light, look(true, true)).accent,
            Color::Rgb(0x1c, 0x7f, 0x78)
        );
        let own = config("[ui]\naccent = \"#ff8800\"");
        assert_eq!(
            Theme::build(&own, look(true, true)).accent,
            Color::Rgb(0xff, 0x88, 0x00)
        );
        let terminal = config("[ui]\ntheme = \"terminal\"\naccent = \"teal\"");
        assert_eq!(Theme::build(&terminal, look(true, true)), Theme::terminal());
        // [colors] accent beats ui.accent.
        let both = config("[ui]\naccent = \"teal\"\n[colors]\naccent = \"#010203\"");
        assert_eq!(
            Theme::build(&both, look(true, true)).accent,
            Color::Rgb(1, 2, 3)
        );
    }

    #[test]
    fn borders_setting() {
        let styles = [
            ("rounded", BorderType::Rounded),
            ("plain", BorderType::Plain),
            ("thick", BorderType::Thick),
            ("double", BorderType::Double),
            ("solid", BorderType::QuadrantOutside),
        ];
        for (setting, style) in styles {
            let chosen = config(&format!("[ui]\nborders = \"{setting}\""));
            let theme = Theme::build(&chosen, look(true, true));
            assert_eq!(theme.borders, style);
            assert!(!theme.joined());
        }
        let terminal = Theme::build(&config("[ui]\ntheme = \"terminal\""), look(true, true));
        assert!(terminal.joined());
        let boxed = config("[ui]\ntheme = \"terminal\"\nborders = \"rounded\"");
        assert!(!Theme::build(&boxed, look(true, true)).joined());
        assert!(!Theme::build(&boxed, look(false, true)).joined());
    }

    #[test]
    fn colors_override_only_what_they_name() {
        let chosen = config(
            "[colors]\noverdue = \"green\"\nbackground = \"#000000\"\nproject = \"bright-cyan\"",
        );
        let t = Theme::build(&chosen, look(true, true));
        let base = Theme::ferrodo_dark();
        assert_eq!(t.role(Role::Overdue).fg, Some(Color::Indexed(2)));
        assert_eq!(t.role(Role::PriorityHigh).fg, Some(base.red));
        assert_eq!(t.role(Role::Project).fg, Some(Color::Indexed(14)));
        assert_eq!(t.bg, Color::Rgb(0, 0, 0));
        assert_eq!(t.surface, base.surface);
        // In terminal, the text colours and the muted, selection and
        // accent ones apply.
        let terminal = config(
            "[ui]\ntheme = \"terminal\"\n[colors]\ntag = \"red\"\nmuted = \"gray\"\n\
             selection = \"blue\"\naccent = \"yellow\"",
        );
        let t = Theme::build(&terminal, look(true, false));
        assert_eq!(t.role(Role::Tag).fg, Some(Color::Indexed(1)));
        assert_eq!(t.muted().fg, Some(Color::Indexed(8)));
        assert_eq!(t.selection().bg, Some(Color::Indexed(4)));
        assert_eq!(t.accent_style().fg, Some(Color::Indexed(3)));
    }

    #[test]
    fn truecolor_reads_colorterm() {
        assert!(truecolor(Some(OsStr::new("truecolor"))));
        assert!(truecolor(Some(OsStr::new("24bit"))));
        assert!(!truecolor(None));
        assert!(!truecolor(Some(OsStr::new(""))));
        assert!(!truecolor(Some(OsStr::new("256color"))));
    }

    #[test]
    fn ferrodo_dark_uses_the_steel_blue_accent() {
        let t = Theme::ferrodo_dark();
        assert!(t.modern && t.colored);
        assert_eq!(t.accent, Color::Rgb(0x6c, 0x9f, 0xd8));
        assert_eq!(t.bg, Color::Rgb(0x17, 0x18, 0x1b));
        assert_eq!(t.borders, ratatui::widgets::BorderType::Rounded);
    }

    #[test]
    fn roles_map_to_palette() {
        let t = Theme::ferrodo_dark();
        assert_eq!(t.role(Role::Overdue).fg, Some(t.red));
        assert_eq!(t.role(Role::PriorityHigh).fg, Some(t.red));
        assert_eq!(t.role(Role::DueToday).fg, Some(t.yellow));
        assert_eq!(t.role(Role::Project).fg, Some(t.blue));
        assert_eq!(t.role(Role::Tag).fg, Some(t.magenta));
        assert_eq!(t.role(Role::PriorityLow).fg, Some(t.low));
        assert_eq!(t.role(Role::Context).fg, Some(t.muted));
        assert!(
            t.role(Role::DoneTitle)
                .add_modifier
                .contains(Modifier::CROSSED_OUT)
        );
        assert!(t.role(Role::Title).add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn terminal_dims_instead_of_a_muted_colour() {
        let t = Theme::terminal();
        assert!(!t.modern);
        assert_eq!(t.role(Role::Overdue).fg, Some(Color::Red));
        assert_eq!(t.muted().fg, None);
        assert!(t.muted().add_modifier.contains(Modifier::DIM));
        assert!(t.selection().add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn monochrome_has_no_colors() {
        let t = Theme::monochrome();
        for role in ROLES {
            let style = t.role(role);
            assert_eq!((style.fg, style.bg), (None, None), "{role:?}");
        }
        assert_eq!((t.selection().fg, t.selection().bg), (None, None));
        assert_eq!((t.accent_style().fg, t.accent_style().bg), (None, None));
    }

    #[test]
    fn every_theme_has_a_distinct_name() {
        let names: Vec<&str> = Theme::all().iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "ferrodo dark",
                "ferrodo light",
                "Catppuccin Mocha",
                "Tokyo Night",
                "terminal"
            ]
        );
    }
}
