//! Projects.

use jiff::Timestamp;

use crate::model::{ProjectId, ProjectName};

/// A project row: a named group of tasks (`@work`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// The row's ID.
    pub id: ProjectId,
    /// The project's name; unique among live projects, ignoring case.
    pub name: ProjectName,
    /// When the project was created.
    pub created_at: Timestamp,
    /// When the project last changed.
    pub updated_at: Timestamp,
    /// When the project was deleted, if it was.
    pub deleted_at: Option<Timestamp>,
}

impl Project {
    /// Whether the project has been deleted.
    #[must_use]
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }
}

/// The project a [`Task`](crate::model::Task) belongs to.
///
/// `id` identifies the exact project row and is the only part the store
/// writes. `name` is filled in when the task is loaded, so it can be shown
/// without a separate lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRef {
    /// The project row this task belongs to.
    pub id: ProjectId,
    /// The project's name when the task was loaded.
    pub name: ProjectName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_is_deleted_follows_deleted_at() {
        let now: Timestamp = "2026-10-09T10:00:00Z".parse().unwrap();
        let mut project = Project {
            id: ProjectId::from_parts(now, 1),
            name: ProjectName::new("work").unwrap(),
            created_at: now,
            updated_at: now,
            deleted_at: None,
        };
        assert!(!project.is_deleted());
        project.deleted_at = Some(now);
        assert!(project.is_deleted());
    }
}
