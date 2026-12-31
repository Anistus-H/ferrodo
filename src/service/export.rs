//! `fdo export`: every project and task as an [`ExportFile`].

use std::collections::BTreeSet;

use crate::error::Result;
use crate::exchange::{EXPORT_FORMAT, EXPORT_VERSION, ExportFile, ProjectRecord, TaskRecord};
use crate::model::timestamp_text;
use crate::service::TaskService;

impl TaskService {
    /// The whole list as an export file: live projects and tasks, or every
    /// row with `include_deleted`. A project an exported task points at is
    /// always included, even if deleted, so the file always imports back.
    /// Projects and tasks are each ordered by creation time, then ID, so two
    /// backups diff cleanly.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn export(&mut self, include_deleted: bool) -> Result<ExportFile> {
        let now = self.clock.moment().now;
        let (projects, tasks) = self
            .store
            .read(|r| Ok((r.all_projects()?, r.all_tasks()?)))?;
        let tasks: Vec<_> = tasks
            .into_iter()
            .filter(|task| include_deleted || !task.is_deleted())
            .collect();
        let used: BTreeSet<String> = tasks
            .iter()
            .filter_map(|task| task.project.as_ref().map(|p| p.id.to_string()))
            .collect();
        let projects = projects
            .iter()
            .filter(|p| include_deleted || !p.is_deleted() || used.contains(&p.id.to_string()))
            .map(ProjectRecord::from_project)
            .collect();
        Ok(ExportFile {
            format: EXPORT_FORMAT.to_string(),
            version: EXPORT_VERSION,
            exported_at: timestamp_text(now),
            projects,
            tasks: tasks.iter().map(TaskRecord::from_task).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::exchange::{EXPORT_FORMAT, EXPORT_VERSION, ExportFile};
    use crate::model::ShortId;
    use crate::service::TaskService;
    use crate::service::test_support::*;

    fn titles(file: &ExportFile) -> Vec<&str> {
        let mut titles: Vec<&str> = file.tasks.iter().map(|t| t.title.as_str()).collect();
        titles.sort_unstable();
        titles
    }

    fn delete(s: &mut TaskService, id: u64) {
        s.delete(&[ShortId::new(id).unwrap()], true).unwrap();
    }

    #[test]
    fn export_lists_live_rows() {
        let (_tmp, mut s) = service();
        let a = add(&mut s, "a @work +x");
        add(&mut s, "b @home");
        add_under(&mut s, "c", 1).unwrap();
        add(&mut s, "r every:week due:today");
        add(&mut s, "gone @old");
        delete(&mut s, 5);
        let file = s.export(false).unwrap();
        assert_eq!(file.format, EXPORT_FORMAT);
        assert_eq!(file.version, EXPORT_VERSION);
        assert_eq!(file.exported_at, "2026-10-09T10:00:00.123Z");
        assert_eq!(titles(&file), ["a", "b", "c", "r"]);
        let mut names: Vec<&str> = file.projects.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        // "old" is live (projects aren't deleted with their tasks).
        assert_eq!(names, ["home", "old", "work"]);
        let c = file.tasks.iter().find(|t| t.title == "c").unwrap();
        assert_eq!(c.parent_id, Some(a.id.to_string()));
        let r = file.tasks.iter().find(|t| t.title == "r").unwrap();
        assert_eq!(r.recurrence.as_ref().unwrap().rule, "1w");
    }

    #[test]
    fn include_deleted_adds_tombstones() {
        let (_tmp, mut s) = service();
        add(&mut s, "a");
        add(&mut s, "gone");
        delete(&mut s, 2);
        let file = s.export(true).unwrap();
        assert_eq!(titles(&file), ["a", "gone"]);
        let gone = file.tasks.iter().find(|t| t.title == "gone").unwrap();
        assert_eq!(gone.deleted_at.as_deref(), Some("2026-10-09T10:00:00.123Z"));
    }

    #[test]
    fn export_includes_referenced_projects() {
        let (_tmp, mut s) = service();
        add(&mut s, "x @work");
        let mut work = project_named(&mut s, "work").unwrap();
        work.deleted_at = Some(now());
        let op = s.operation("test", s.clock.moment());
        s.store.write(&op, |w| w.update_project(&work)).unwrap();
        // Live projects only, plus the deleted one a live task points at.
        let file = s.export(false).unwrap();
        assert_eq!(file.projects.len(), 1);
        assert_eq!(file.projects[0].id, work.id.to_string());
        assert!(file.projects[0].deleted_at.is_some());
        // Deleted projects nothing points at stay out without the flag.
        add(&mut s, "y @home");
        let mut home = project_named(&mut s, "home").unwrap();
        home.deleted_at = Some(now());
        delete(&mut s, 2);
        s.store.write(&op, |w| w.update_project(&home)).unwrap();
        assert_eq!(s.export(false).unwrap().projects.len(), 1);
        assert_eq!(s.export(true).unwrap().projects.len(), 2);
    }

    #[test]
    fn same_millisecond_rows_keep_short_id_order() {
        // The test clock gives every task the same created_at.
        let (_tmp, mut s) = service();
        let titles = ["a", "b", "c", "d", "e", "f", "g"];
        for title in titles {
            add(&mut s, title);
        }
        let file = s.export(false).unwrap();
        let exported: Vec<&str> = file.tasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(exported, titles);
    }

    #[test]
    fn export_order_is_stable() {
        let (_tmp, mut s) = service();
        for title in ["a @p1", "b @p2", "c @p3", "d", "e"] {
            add(&mut s, title);
        }
        let file = s.export(false).unwrap();
        // Tasks by creation time, then short ID (see
        // same_millisecond_rows_keep_short_id_order); projects by creation
        // time, then ID.
        let tasks: Vec<&str> = file.tasks.iter().map(|t| t.created_at.as_str()).collect();
        assert!(tasks.is_sorted(), "{tasks:?}");
        let projects: Vec<(&str, &str)> = file
            .projects
            .iter()
            .map(|p| (p.created_at.as_str(), p.id.as_str()))
            .collect();
        assert!(projects.is_sorted(), "{projects:?}");
        assert_eq!(s.export(false).unwrap(), file);
    }
}
