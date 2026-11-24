//! Whether a task is open or done.

use jiff::Timestamp;

/// Whether a task is open or done. A done task always knows when it was
/// completed: there is no way to be done without a completion time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Still to do.
    Open,
    /// Completed.
    Done {
        /// When the task was completed.
        completed_at: Timestamp,
    },
}

impl Status {
    /// Whether the task is done.
    #[must_use]
    pub fn is_done(&self) -> bool {
        matches!(self, Self::Done { .. })
    }

    /// When the task was completed, or `None` if it is open.
    #[must_use]
    pub fn completed_at(&self) -> Option<Timestamp> {
        match self {
            Self::Open => None,
            Self::Done { completed_at } => Some(*completed_at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_is_not_done() {
        assert!(!Status::Open.is_done());
        assert_eq!(Status::Open.completed_at(), None);
    }

    #[test]
    fn done_carries_its_time() {
        let at: Timestamp = "2026-10-09T10:00:00Z".parse().unwrap();
        let status = Status::Done { completed_at: at };
        assert!(status.is_done());
        assert_eq!(status.completed_at(), Some(at));
    }
}
