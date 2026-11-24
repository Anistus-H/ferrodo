//! Task priority.

/// How important a task is. A task with no priority holds
/// `Option::<Priority>::None`.
///
/// The variants are declared from lowest to highest, so the derived ordering
/// gives `Low < Med < High`, and `None` sorts below all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// `p:low`
    Low,
    /// `p:med`
    Med,
    /// `p:high`
    High,
}

impl Priority {
    /// The number stored in the database: 1 (low), 2 (med) or 3 (high).
    /// The database stores 0 for "no priority".
    #[must_use]
    pub fn level(self) -> u8 {
        match self {
            Self::Low => 1,
            Self::Med => 2,
            Self::High => 3,
        }
    }

    /// The priority stored as `level`; `None` for anything but 1, 2 or 3.
    #[must_use]
    pub fn from_level(level: u8) -> Option<Self> {
        match level {
            1 => Some(Self::Low),
            2 => Some(Self::Med),
            3 => Some(Self::High),
            _ => None,
        }
    }

    /// The long name used in the canonical task text and in JSON:
    /// `"low"`, `"med"` or `"high"`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Med => "med",
            Self::High => "high",
        }
    }

    /// The priority with exactly this long name. Short forms like `h` are
    /// handled by the task parser, not here.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "low" => Some(Self::Low),
            "med" => Some(Self::Med),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Priority; 3] = [Priority::Low, Priority::Med, Priority::High];

    #[test]
    fn priorities_order_low_to_high() {
        assert!(Priority::Low < Priority::Med);
        assert!(Priority::Med < Priority::High);
        // "No priority" sorts below every priority.
        assert!(None < Some(Priority::Low));
    }

    #[test]
    fn level_round_trips() {
        assert_eq!(ALL.map(Priority::level), [1, 2, 3]);
        for p in ALL {
            assert_eq!(Priority::from_level(p.level()), Some(p));
        }
    }

    #[test]
    fn from_level_rejects_out_of_range() {
        for level in [0, 4, 255] {
            assert_eq!(Priority::from_level(level), None, "{level}");
        }
    }

    #[test]
    fn name_round_trips() {
        assert_eq!(ALL.map(Priority::name), ["low", "med", "high"]);
        for p in ALL {
            assert_eq!(Priority::from_name(p.name()), Some(p));
        }
    }

    #[test]
    fn from_name_is_exact() {
        for name in ["h", "High", "HIGH", "medium", ""] {
            assert_eq!(Priority::from_name(name), None, "{name:?}");
        }
    }
}
