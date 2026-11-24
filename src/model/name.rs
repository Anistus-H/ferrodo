//! Project and tag names.
//!
//! Both follow the same rule: 1 to 50 ASCII characters, starting with a
//! letter or digit, then letters, digits, `-` or `_`. The word `none` is
//! reserved in any letter case, because `none` is a keyword in the task
//! grammar (for example, `@none` clears a task's project when editing).

use std::fmt;

/// The longest allowed name, in characters.
const MAX_LEN: usize = 50;

/// Whether `name` satisfies the shared project/tag name rule.
fn is_valid(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false; // empty
    };
    name.len() <= MAX_LEN
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !name.eq_ignore_ascii_case("none")
}

/// A valid project name, in the letter case the user typed.
///
/// Equality is exact (`Work` != `work`). Project names are unique without
/// regard to case, but that is checked by the store, which sees every project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectName(String);

impl ProjectName {
    /// A project name, or `None` if `name` breaks the name rule:
    ///
    /// - 1 to 50 ASCII characters;
    /// - the first is a letter or digit, the rest are letters, digits, `-`
    ///   or `_`;
    /// - not `none` in any letter case (it is a keyword: `@none` clears a
    ///   task's project).
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        is_valid(name).then(|| Self(name.to_owned()))
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A valid tag name, always stored in lowercase (`Backend` becomes `backend`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagName(String);

impl TagName {
    /// A tag name converted to lowercase, or `None` if `name` breaks the name
    /// rule (the same as for projects):
    ///
    /// - 1 to 50 ASCII characters;
    /// - the first is a letter or digit, the rest are letters, digits, `-`
    ///   or `_`;
    /// - not `none` in any letter case (it is a keyword in the task grammar).
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        is_valid(name).then(|| Self(name.to_ascii_lowercase()))
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TagName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: [&str; 4] = ["a", "work", "my-project_2", "9lives"];

    #[test]
    fn valid_names_are_accepted() {
        let longest = "x".repeat(50);
        for name in VALID.into_iter().chain([longest.as_str()]) {
            assert!(ProjectName::new(name).is_some(), "project {name:?}");
            assert!(TagName::new(name).is_some(), "tag {name:?}");
        }
    }

    #[test]
    fn invalid_names_are_rejected() {
        let too_long = "x".repeat(51);
        for name in [
            "",
            too_long.as_str(),
            "-a",
            "_a",
            "a b",
            "@work",
            "+tag",
            "café",
            "a.b",
        ] {
            assert_eq!(ProjectName::new(name), None, "project {name:?}");
            assert_eq!(TagName::new(name), None, "tag {name:?}");
        }
    }

    #[test]
    fn none_is_reserved_in_any_case() {
        for name in ["none", "None", "NONE"] {
            assert_eq!(ProjectName::new(name), None, "project {name:?}");
            assert_eq!(TagName::new(name), None, "tag {name:?}");
        }
    }

    #[test]
    fn tag_names_are_lowercased() {
        assert_eq!(TagName::new("Backend").unwrap().as_str(), "backend");
    }

    #[test]
    fn project_names_keep_their_case() {
        assert_eq!(ProjectName::new("Work").unwrap().as_str(), "Work");
    }

    #[test]
    fn display_shows_the_name() {
        assert_eq!(ProjectName::new("work").unwrap().to_string(), "work");
        assert_eq!(TagName::new("Urgent").unwrap().to_string(), "urgent");
    }
}
