//! Renaming projects and tags, merging into an existing name (spec §8.1).
//!
//! A rename changes the project or tag row. A tag rename also bumps every
//! live task carrying the tag, because export carries tags as names inside
//! tasks and import keeps the newer task (§11). When the new name already
//! belongs to another row, the two are merged: every live task moves to it
//! and the old row is soft-deleted. Each call is one undo step.

use super::TaskService;
use crate::error::{Error, Result};
use crate::model::{ProjectName, ProjectRef, TagName};
use crate::parse::{NAME_HINT, PROJECT_NONE_HINT, tag_hint};

/// What a rename did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameOutcome {
    /// The row got the new name.
    Renamed,
    /// The new name belonged to another row; everything moved to it.
    Merged,
    /// The name was already exactly that; nothing was written.
    Unchanged,
}

/// What [`TaskService::rename_project`] or [`TaskService::rename_tag`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameReport {
    /// Renamed, merged or unchanged.
    pub outcome: RenameOutcome,
    /// The old name as it was stored.
    pub old: String,
    /// The name now: the new name (a merge keeps the existing row's
    /// spelling; tags are lowercase), or the old one when unchanged.
    pub new: String,
    /// The live tasks under the old name.
    pub tasks: usize,
}

impl TaskService {
    /// Renames the project `old` (found ignoring case) to `new`, or merges it
    /// into the project already named `new`, as one undoable step.
    ///
    /// # Errors
    ///
    /// [`Error::NotAllowed`] when there is no project `old`;
    /// [`Error::InvalidToken`] when `new` isn't a valid project name (`none`
    /// is reserved for "no project"); database errors.
    pub fn rename_project(&mut self, old: &str, new: &str) -> Result<RenameReport> {
        let missing = || Error::NotAllowed {
            reason: format!("no project named \"{old}\""),
            hint: Some("see fdo projects"),
        };
        let old_name = ProjectName::new(old).ok_or_else(missing)?;
        let new_name = ProjectName::new(new)
            .filter(|name| !name.as_str().eq_ignore_ascii_case("none"))
            .ok_or_else(|| invalid("project name", new))?;
        let moment = self.clock.moment();
        let op = self.operation("rename project", moment);
        self.store.write(&op, |w| {
            let mut from = w.reader().project_by_name(&old_name)?.ok_or_else(missing)?;
            let existing = w.reader().project_by_name(&new_name)?;
            let mut tasks: Vec<_> = w
                .reader()
                .live_tasks()?
                .into_iter()
                .filter(|t| t.project.as_ref().is_some_and(|p| p.id == from.id))
                .collect();
            let mut report = RenameReport {
                outcome: RenameOutcome::Renamed,
                old: from.name.as_str().to_string(),
                new: new_name.as_str().to_string(),
                tasks: tasks.len(),
            };
            match existing.filter(|to| to.id != from.id) {
                None if from.name == new_name => {
                    report.outcome = RenameOutcome::Unchanged;
                    report.new.clone_from(&report.old);
                    return Ok(report);
                }
                None => {
                    from.name = new_name;
                    from.updated_at = moment.now;
                    w.update_project(&from)?;
                }
                Some(to) => {
                    let target = ProjectRef {
                        id: to.id,
                        name: to.name.clone(),
                    };
                    for task in &mut tasks {
                        task.project = Some(target.clone());
                        task.updated_at = moment.now;
                        w.update_task(task)?;
                    }
                    from.deleted_at = Some(moment.now);
                    from.updated_at = moment.now;
                    w.update_project(&from)?;
                    report.outcome = RenameOutcome::Merged;
                    report.new = to.name.as_str().to_string();
                }
            }
            w.set_description(format!("rename project {}", report.old));
            Ok(report)
        })
    }

    /// Renames the tag `old` to `new`, or merges it into the tag already
    /// named `new`, as one undoable step. Every live task carrying `old` is
    /// bumped.
    ///
    /// # Errors
    ///
    /// [`Error::NotAllowed`] when there is no tag `old`;
    /// [`Error::InvalidToken`] when `new` isn't a valid tag name; database
    /// errors.
    pub fn rename_tag(&mut self, old: &str, new: &str) -> Result<RenameReport> {
        let missing = || Error::NotAllowed {
            reason: format!("no tag named \"{old}\""),
            hint: Some("see fdo tags"),
        };
        let old_name = TagName::new(old).ok_or_else(missing)?;
        let new_name = TagName::new(new).ok_or_else(|| invalid("tag name", new))?;
        let moment = self.clock.moment();
        let op = self.operation("rename tag", moment);
        self.store.write(&op, |w| {
            let mut from = w.reader().tag_by_name(&old_name)?.ok_or_else(missing)?;
            let existing = w.reader().tag_by_name(&new_name)?;
            let tasks: Vec<_> = w
                .reader()
                .live_tasks()?
                .into_iter()
                .filter(|t| t.tags.contains(&from.name))
                .collect();
            let mut report = RenameReport {
                outcome: RenameOutcome::Renamed,
                old: from.name.as_str().to_string(),
                new: new_name.as_str().to_string(),
                tasks: tasks.len(),
            };
            let merging = existing.is_some_and(|to| to.id != from.id);
            if !merging && from.name == new_name {
                report.outcome = RenameOutcome::Unchanged;
                return Ok(report);
            }
            if !merging {
                // Rename the row first, so the tasks' new tag name resolves
                // to it.
                from.name = new_name.clone();
                from.updated_at = moment.now;
                w.update_tag(&from)?;
            }
            for mut task in tasks {
                task.tags.remove(&old_name);
                task.tags.insert(new_name.clone());
                task.updated_at = moment.now;
                w.update_task(&task)?;
            }
            if merging {
                from.deleted_at = Some(moment.now);
                from.updated_at = moment.now;
                w.update_tag(&from)?;
                report.outcome = RenameOutcome::Merged;
            }
            w.set_description(format!("rename tag {}", report.old));
            Ok(report)
        })
    }
}

/// An invalid new name, reported like an invalid `@name` / `+name`; `none`
/// gets its own hint (it's reserved).
fn invalid(what: &'static str, name: &str) -> Error {
    let expected = match what {
        "tag name" => tag_hint(name),
        _ if name.eq_ignore_ascii_case("none") => PROJECT_NONE_HINT,
        _ => NAME_HINT,
    };
    Error::InvalidToken {
        what,
        value: name.to_string(),
        token: name.to_string(),
        expected,
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;
    use crate::model::{ShortId, Task};
    use crate::service::View;

    fn task(s: &mut TaskService, id: u64) -> Task {
        by_short_id(s, id).unwrap()
    }

    fn tags(s: &mut TaskService, id: u64) -> Vec<String> {
        task(s, id)
            .tags
            .iter()
            .map(|t| t.as_str().to_string())
            .collect()
    }

    fn project(s: &mut TaskService, id: u64) -> Option<String> {
        task(s, id).project.map(|p| p.name.as_str().to_string())
    }

    /// Saves task `id` as last changed on Oct 1, so a bump to `now()` shows.
    fn age(s: &mut TaskService, id: u64) {
        let mut t = task(s, id);
        t.updated_at = ts("2026-10-01T00:00:00.000Z");
        save(s, &t);
    }

    fn report(outcome: RenameOutcome, old: &str, new: &str, tasks: usize) -> RenameReport {
        RenameReport {
            outcome,
            old: old.to_string(),
            new: new.to_string(),
            tasks,
        }
    }

    #[test]
    fn plain_project_rename() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work");
        add(&mut s, "b @work");
        age(&mut s, 1);
        let id = project_named(&mut s, "work").unwrap().id;
        assert_eq!(
            s.rename_project("work", "job").unwrap(),
            report(RenameOutcome::Renamed, "work", "job", 2)
        );
        assert_eq!(project_named(&mut s, "job").unwrap().id, id);
        assert_eq!(project_named(&mut s, "work"), None);
        assert_eq!(project(&mut s, 1).as_deref(), Some("job"));
        assert_eq!(project(&mut s, 2).as_deref(), Some("job"));
        // Only the project row changes.
        assert_eq!(task(&mut s, 1).updated_at, ts("2026-10-01T00:00:00.000Z"));
    }

    #[test]
    fn plain_tag_rename_bumps_tasks() {
        let (_tmp, mut s) = service();
        add(&mut s, "a +bug");
        add(&mut s, "b +bug +ui");
        add(&mut s, "c +ui");
        for id in 1..=3 {
            age(&mut s, id);
        }
        let id = tag_named(&mut s, "bug").unwrap().id;
        assert_eq!(
            s.rename_tag("bug", "defect").unwrap(),
            report(RenameOutcome::Renamed, "bug", "defect", 2)
        );
        assert_eq!(tag_named(&mut s, "defect").unwrap().id, id);
        assert_eq!(tag_named(&mut s, "bug"), None);
        assert_eq!(tags(&mut s, 1), ["defect"]);
        assert_eq!(tags(&mut s, 2), ["defect", "ui"]);
        // Tagged tasks are bumped (export carries tags as names); others not.
        assert_eq!(task(&mut s, 1).updated_at, now());
        assert_eq!(task(&mut s, 2).updated_at, now());
        assert_eq!(task(&mut s, 3).updated_at, ts("2026-10-01T00:00:00.000Z"));
    }

    #[test]
    fn project_merge_moves_everything() {
        let (_tmp, mut s) = service();
        add(&mut s, "P @work");
        add_under(&mut s, "x", 1).unwrap();
        add_under(&mut s, "y", 1).unwrap();
        add(&mut s, "done @work");
        s.complete(&[ShortId::new(4).unwrap()], false).unwrap();
        add(&mut s, "other @job");
        let old = project_named(&mut s, "work").unwrap();
        let job = project_named(&mut s, "job").unwrap();
        assert_eq!(
            s.rename_project("work", "JOB").unwrap(),
            report(RenameOutcome::Merged, "work", "job", 4)
        );
        for id in 1..=5 {
            assert_eq!(task(&mut s, id).project.unwrap().id, job.id, "task {id}");
        }
        assert_eq!(project_named(&mut s, "work"), None);
        let gone = s
            .store
            .read(|r| r.project(old.id))
            .unwrap()
            .expect("the old row is kept, soft-deleted");
        assert_eq!(gone.deleted_at, Some(now()));
    }

    #[test]
    fn tag_merge_with_both_tags() {
        let (_tmp, mut s) = service();
        add(&mut s, "a +bug +defect");
        add(&mut s, "b +bug");
        assert_eq!(
            s.rename_tag("bug", "defect").unwrap(),
            report(RenameOutcome::Merged, "bug", "defect", 2)
        );
        assert_eq!(tags(&mut s, 1), ["defect"]);
        assert_eq!(tags(&mut s, 2), ["defect"]);
        assert_eq!(tag_named(&mut s, "bug"), None);
    }

    #[test]
    fn case_only_project_rename() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work");
        let id = project_named(&mut s, "work").unwrap().id;
        assert_eq!(
            s.rename_project("work", "Work").unwrap(),
            report(RenameOutcome::Renamed, "work", "Work", 1)
        );
        assert_eq!(project_named(&mut s, "WORK").unwrap().id, id);
        assert_eq!(project(&mut s, 1).as_deref(), Some("Work"));
        assert_eq!(
            s.rename_project("WORK", "Work").unwrap(),
            report(RenameOutcome::Unchanged, "Work", "Work", 1)
        );
        // The unchanged call added no step: undo reverts the rename.
        assert_eq!(s.undo().unwrap().as_deref(), Some("rename project work"));
    }

    #[test]
    fn same_name_writes_nothing() {
        let (_tmp, mut s) = service();
        add(&mut s, "a +bug");
        assert_eq!(
            s.rename_tag("bug", "BUG").unwrap(),
            report(RenameOutcome::Unchanged, "bug", "bug", 1)
        );
        assert_eq!(s.undo().unwrap().as_deref(), Some("add 1"));
    }

    #[test]
    fn unknown_old_names() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work +bug");
        let err = s.rename_project("nope", "x").unwrap_err();
        assert_eq!(err.to_string(), "no project named \"nope\"");
        assert_eq!(err.hint(), Some("see fdo projects"));
        assert_eq!(err.exit_code(), 2);
        let err = s.rename_tag("nope", "x").unwrap_err();
        assert_eq!(err.to_string(), "no tag named \"nope\"");
        assert_eq!(err.hint(), Some("see fdo tags"));
        let err = s.rename_project("bad name!", "x").unwrap_err();
        assert_eq!(err.to_string(), "no project named \"bad name!\"");
    }

    #[test]
    fn invalid_new_names() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work +bug");
        for new in ["bad name!", "None", "none"] {
            match s.rename_project("work", new) {
                Err(Error::InvalidToken { what, .. }) => assert_eq!(what, "project name", "{new}"),
                other => panic!("{new}: {other:?}"),
            }
        }
        let hint = |err: Error| err.hint().map(str::to_string);
        assert_eq!(
            hint(s.rename_project("work", "None").unwrap_err()).as_deref(),
            Some("\"none\" is reserved (@none means no project)")
        );
        assert_eq!(
            hint(s.rename_tag("bug", "none").unwrap_err()).as_deref(),
            Some("\"none\" is reserved; choose another tag name")
        );
        match s.rename_tag("bug", "x y") {
            Err(err @ Error::InvalidToken { .. }) => assert_eq!(err.exit_code(), 2),
            other => panic!("{other:?}"),
        }
        assert_eq!(project(&mut s, 1).as_deref(), Some("work"));
    }

    #[test]
    fn undo_reverses_each_rename() {
        type Rename = fn(&mut TaskService) -> Result<RenameReport>;
        let cases: [(&str, Rename, &str); 4] = [
            (
                "plain project",
                |s| s.rename_project("work", "job"),
                "rename project work",
            ),
            (
                "plain tag",
                |s| s.rename_tag("bug", "defect"),
                "rename tag bug",
            ),
            (
                "project merge",
                |s| s.rename_project("work", "home"),
                "rename project work",
            ),
            ("tag merge", |s| s.rename_tag("bug", "ui"), "rename tag bug"),
        ];
        for (name, rename, description) in cases {
            let (_tmp, mut s) = service();
            add(&mut s, "a @work +bug");
            add(&mut s, "b @work +bug +ui");
            add(&mut s, "c @home +ui");
            let before: Vec<Task> = (1..=3).map(|id| task(&mut s, id)).collect();
            let work = project_named(&mut s, "work").unwrap();
            let bug = tag_named(&mut s, "bug").unwrap();
            rename(&mut s).unwrap();
            assert_eq!(s.undo().unwrap().as_deref(), Some(description), "{name}");
            let after: Vec<Task> = (1..=3).map(|id| task(&mut s, id)).collect();
            assert_eq!(after, before, "{name}");
            assert_eq!(
                project_named(&mut s, "work").map(|p| p.id),
                Some(work.id),
                "{name}"
            );
            assert_eq!(
                tag_named(&mut s, "bug").map(|t| t.id),
                Some(bug.id),
                "{name}"
            );
        }
    }

    #[test]
    fn listings_agree_after_a_merge() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work");
        add(&mut s, "b @work");
        add(&mut s, "c @job");
        s.rename_project("work", "job").unwrap();
        let projects = s.projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].0.name.as_str(), "job");
        assert_eq!(projects[0].1, 3);
        let job = projects[0].0.name.clone();
        assert_eq!(s.view(&View::Project(job), "").unwrap().len(), 3);
    }
}
