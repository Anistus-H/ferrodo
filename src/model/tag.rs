//! Tags.

use jiff::Timestamp;

use crate::model::{TagId, TagName};

/// A tag row (`+backend`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// The row's ID.
    pub id: TagId,
    /// The tag's name (lowercase); unique among live tags.
    pub name: TagName,
    /// When the tag was created.
    pub created_at: Timestamp,
    /// When the tag last changed.
    pub updated_at: Timestamp,
    /// When the tag was deleted, if it was.
    pub deleted_at: Option<Timestamp>,
}

impl Tag {
    /// Whether the tag has been deleted.
    #[must_use]
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_is_deleted_follows_deleted_at() {
        let now: Timestamp = "2026-10-09T10:00:00Z".parse().unwrap();
        let mut tag = Tag {
            id: TagId::from_parts(now, 1),
            name: TagName::new("backend").unwrap(),
            created_at: now,
            updated_at: now,
            deleted_at: None,
        };
        assert!(!tag.is_deleted());
        tag.deleted_at = Some(now);
        assert!(tag.is_deleted());
    }
}
