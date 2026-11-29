//! Editing a task with modifiers (`@work +urgent -old p:h due:fri every:none`)
//! and options (`--title`, `--note`).
//!
//! Every change is applied to a copy of the task and the result is checked
//! once, so modifiers that are only valid together (`due:none every:none`)
//! work. An edit that changes nothing writes nothing.

use jiff::civil::Date;

use super::{TaskService, ensure_tag, project_ref};
use crate::error::{Error, Result};
use crate::model::{Recurrence, Schedule, ShortId, Task};
use crate::parse::{Change, EditChanges, RULE_HINT, first_due, parse_edit, parse_title};

/// What `edit` takes besides the modifiers.
#[derive(Debug, Clone, Default)]
pub struct EditOptions {
    /// A new title (`--title`), checked like a quick-add title.
    pub title: Option<String>,
    /// New notes (`--note`); empty or whitespace-only notes clear them.
    pub notes: Option<String>,
    /// Move under a parent (`--parent N`) or out of one (`--no-parent`).
    pub parent: Change<ShortId>,
}

/// What [`TaskService::edit`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditReport {
    /// The task after the edit.
    pub task: Task,
    /// Whether anything changed; when not, nothing was written.
    pub changed: bool,
    /// Subtasks whose project followed their parent's new project (I3).
    pub subtasks_moved: Vec<ShortId>,
}

impl TaskService {
    /// Edits a task, as one undoable step.
    ///
    /// # Errors
    ///
    /// The modifier errors from [`parse_edit`], [`Error::EmptyTitle`] and
    /// [`Error::InvalidTitle`] for `--title`, [`Error::TaskNotFound`] for an
    /// ID with no live task, [`Error::NotAllowed`] for a change that would
    /// break a rule (a project or recurrence on a subtask, `due:none` on a
    /// recurring task), and database errors. Nothing changes when it fails.
    pub fn edit(
        &mut self,
        id: ShortId,
        modifiers: &str,
        options: EditOptions,
    ) -> Result<EditReport> {
        let moment = self.clock.moment();
        let changes = parse_edit(modifiers, moment.today)?;
        let title = options.title.as_deref().map(parse_title).transpose()?;
        let notes = options
            .notes
            .map(|notes| Some(notes).filter(|notes| !notes.trim().is_empty()));
        let op = self.operation("edit", moment);
        self.store.write(&op, |w| {
            let original = w
                .reader()
                .task_by_short_id(id)?
                .ok_or(Error::TaskNotFound { id: id.get() })?;

            // Every rule is checked before anything is written (a new
            // project or tag is a write).
            if original.parent.is_some() {
                check_subtask(&original, &changes)?;
            }
            let schedule = schedule(&original.schedule, &changes, moment.today)?;

            let mut task = original.clone();
            task.schedule = schedule;
            if let Some(title) = title {
                task.title = title;
            }
            if let Some(notes) = notes {
                task.notes = notes;
            }
            match &changes.priority {
                Change::Keep => {}
                Change::Set(priority) => task.priority = Some(*priority),
                Change::Clear => task.priority = None,
            }
            match &changes.project {
                Change::Keep => {}
                Change::Set(name) => task.project = Some(project_ref(w, name, moment.now)?),
                Change::Clear => task.project = None,
            }
            for tag in &changes.add_tags {
                ensure_tag(w, tag, moment.now)?;
                task.tags.insert(tag.clone());
            }
            for tag in &changes.remove_tags {
                task.tags.remove(tag);
            }

            if task == original {
                return Ok(EditReport {
                    task,
                    changed: false,
                    subtasks_moved: Vec::new(),
                });
            }
            task.updated_at = moment.now;
            w.update_task(&task)?;

            let mut subtasks_moved = Vec::new();
            if task.project != original.project {
                for mut sub in w.reader().subtasks(task.id)? {
                    sub.project.clone_from(&task.project);
                    sub.updated_at = moment.now;
                    w.update_task(&sub)?;
                    subtasks_moved.push(sub.short_id);
                }
            }
            w.set_description(format!("edit {}", id.get()));
            Ok(EditReport {
                task,
                changed: true,
                subtasks_moved,
            })
        })
    }
}

/// A subtask's project follows its parent (I3) and it cannot recur (I5).
fn check_subtask(task: &Task, changes: &EditChanges) -> Result<()> {
    if changes.project != Change::Keep {
        return Err(Error::NotAllowed {
            reason: format!("task {} is a subtask", task.short_id.get()),
            hint: Some("its project follows its parent; use --no-parent first"),
        });
    }
    if matches!(changes.every, Change::Set(_)) {
        return Err(Error::NotAllowed {
            reason: "subtasks cannot recur".to_string(),
            hint: Some("leave out every:"),
        });
    }
    Ok(())
}

/// The schedule after `due:` and `every:`. Setting `every:` anchors the
/// series on the resulting due date; a recurring task keeps a due date (I6).
fn schedule(old: &Schedule, changes: &EditChanges, today: Date) -> Result<Schedule> {
    let needs_due = |hint| Error::NotAllowed {
        reason: "a recurring task needs a due date".to_string(),
        hint: Some(hint),
    };
    let due = match changes.due {
        Change::Keep => old.due(),
        Change::Set(date) => Some(date),
        Change::Clear => None,
    };
    let plain = |due: Option<Date>| due.map_or(Schedule::Unscheduled, Schedule::Due);
    match changes.every {
        Change::Set(rule) => {
            let due = match (due, &changes.due) {
                (Some(due), _) => due,
                (None, Change::Clear) => return Err(needs_due("leave out due:none")),
                (None, _) => first_due(rule, today).ok_or_else(|| Error::InvalidToken {
                    what: "recurrence",
                    value: rule.to_string(),
                    token: format!("every:{rule}"),
                    expected: RULE_HINT,
                })?,
            };
            Ok(Schedule::Recurring {
                due,
                recurrence: Recurrence { rule, anchor: due },
            })
        }
        Change::Clear => Ok(plain(due)),
        Change::Keep => match (old.recurrence(), due) {
            (Some(recurrence), Some(due)) => Ok(Schedule::Recurring {
                due,
                recurrence: *recurrence,
            }),
            (Some(_), None) => Err(needs_due("add every:none to stop it recurring")),
            (None, due) => Ok(plain(due)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Priority, Status, TagName};
    use crate::parse::parse_rule;
    use crate::service::test_support::*;

    fn sid(n: u64) -> ShortId {
        ShortId::new(n).unwrap()
    }

    fn edit(service: &mut TaskService, id: u64, mods: &str) -> EditReport {
        service.edit(sid(id), mods, EditOptions::default()).unwrap()
    }

    fn edit_err(service: &mut TaskService, id: u64, mods: &str) -> Error {
        service
            .edit(sid(id), mods, EditOptions::default())
            .unwrap_err()
    }

    fn options(title: Option<&str>, notes: Option<&str>) -> EditOptions {
        EditOptions {
            title: title.map(str::to_string),
            notes: notes.map(str::to_string),
            ..EditOptions::default()
        }
    }

    fn get(service: &mut TaskService, id: u64) -> Task {
        by_short_id(service, id).unwrap()
    }

    fn assert_not_allowed(err: &Error, reason: &str, hint: &str) {
        assert!(matches!(err, Error::NotAllowed { .. }), "{err:?}");
        assert_eq!(err.to_string(), reason);
        assert_eq!(err.hint(), Some(hint));
    }

    fn recurring(due: &str, rule: &str, anchor: &str) -> Schedule {
        Schedule::Recurring {
            due: d(due),
            recurrence: Recurrence {
                rule: parse_rule(rule).unwrap(),
                anchor: d(anchor),
            },
        }
    }

    fn project_name(task: &Task) -> Option<&str> {
        task.project.as_ref().map(|p| p.name.as_str())
    }

    /// Task 1 `@a` with subtasks 2 and 3.
    fn family(service: &mut TaskService) {
        add(service, "Parent @a");
        add_under(service, "first", 1).unwrap();
        add_under(service, "second", 1).unwrap();
    }

    #[test]
    fn sets_the_title() {
        let (_tmp, mut service) = service();
        add(&mut service, "Old");
        let report = service
            .edit(sid(1), "", options(Some("New name"), None))
            .unwrap();
        assert!(report.changed);
        assert_eq!(report.task.title.as_str(), "New name");
        assert_eq!(get(&mut service, 1).title.as_str(), "New name");
        assert_eq!(get(&mut service, 1).updated_at, now());
    }

    #[test]
    fn a_bad_title_changes_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "Old");
        let err = service.edit(sid(1), "", options(Some(""), None));
        assert!(matches!(err, Err(Error::EmptyTitle)), "{err:?}");
        let err = service.edit(sid(1), "", options(Some("a\u{7}"), None));
        assert!(matches!(err, Err(Error::InvalidTitle { .. })), "{err:?}");
        assert_eq!(get(&mut service, 1).title.as_str(), "Old");
    }

    #[test]
    fn sets_and_clears_notes() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        service.edit(sid(1), "", options(None, Some("x"))).unwrap();
        assert_eq!(get(&mut service, 1).notes.as_deref(), Some("x"));
        service.edit(sid(1), "", options(None, Some("  "))).unwrap();
        assert_eq!(get(&mut service, 1).notes, None);
    }

    #[test]
    fn reuses_a_project_whatever_its_case() {
        let (_tmp, mut service) = service();
        add(&mut service, "x @work");
        add(&mut service, "y");
        let report = edit(&mut service, 2, "@Work");
        assert_eq!(report.task.project, get(&mut service, 1).project);
    }

    #[test]
    fn creates_and_clears_a_project() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        edit(&mut service, 1, "@home");
        assert!(project_named(&mut service, "home").is_some());
        assert_eq!(project_name(&get(&mut service, 1)), Some("home"));
        edit(&mut service, 1, "@none");
        assert_eq!(get(&mut service, 1).project, None);
    }

    #[test]
    fn adds_and_removes_tags() {
        let (_tmp, mut service) = service();
        add(&mut service, "x +a +b");
        edit(&mut service, 1, "+c -a -zzz");
        let tags: Vec<_> = get(&mut service, 1).tags.into_iter().collect();
        assert_eq!(tags, ["b", "c"].map(|t| TagName::new(t).unwrap()));
        assert!(tag_named(&mut service, "c").is_some());
        assert!(!edit(&mut service, 1, "-zzz").changed);
    }

    #[test]
    fn sets_and_clears_the_priority() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        edit(&mut service, 1, "p:h");
        assert_eq!(get(&mut service, 1).priority, Some(Priority::High));
        edit(&mut service, 1, "p:none");
        assert_eq!(get(&mut service, 1).priority, None);
    }

    #[test]
    fn sets_and_clears_the_due_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        edit(&mut service, 1, "due:2026-10-20");
        assert_eq!(
            get(&mut service, 1).schedule,
            Schedule::Due(d("2026-10-20"))
        );
        edit(&mut service, 1, "due:none");
        assert_eq!(get(&mut service, 1).schedule, Schedule::Unscheduled);
    }

    #[test]
    fn recurrence_without_a_due_date_gets_the_implied_one() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        add(&mut service, "y");
        edit(&mut service, 1, "every:week");
        let want = recurring("2026-10-09", "week", "2026-10-09");
        assert_eq!(get(&mut service, 1).schedule, want);
        edit(&mut service, 2, "every:mon");
        let want = recurring("2026-10-12", "mon", "2026-10-12");
        assert_eq!(get(&mut service, 2).schedule, want);
    }

    #[test]
    fn recurrence_keeps_an_existing_due_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "x due:2026-10-20");
        edit(&mut service, 1, "every:week");
        let want = recurring("2026-10-20", "week", "2026-10-20");
        assert_eq!(get(&mut service, 1).schedule, want);
    }

    #[test]
    fn setting_recurrence_again_resets_the_anchor() {
        let (_tmp, mut service) = service();
        let mut task = add(&mut service, "x due:2026-10-20 every:week");
        task.schedule = recurring("2026-10-20", "week", "2026-10-13");
        save(&mut service, &task);
        edit(&mut service, 1, "every:2w");
        let want = recurring("2026-10-20", "2w", "2026-10-20");
        assert_eq!(get(&mut service, 1).schedule, want);
    }

    #[test]
    fn moving_a_recurring_due_date_keeps_the_anchor() {
        let (_tmp, mut service) = service();
        add(&mut service, "x due:2026-10-20 every:week");
        edit(&mut service, 1, "due:2026-10-30");
        let want = recurring("2026-10-30", "week", "2026-10-20");
        assert_eq!(get(&mut service, 1).schedule, want);
    }

    #[test]
    fn stopping_recurrence_keeps_the_due_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "x due:2026-10-20 every:week");
        edit(&mut service, 1, "every:none");
        assert_eq!(
            get(&mut service, 1).schedule,
            Schedule::Due(d("2026-10-20"))
        );
    }

    #[test]
    fn a_recurring_task_needs_a_due_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "x due:2026-10-20 every:week");
        let err = edit_err(&mut service, 1, "due:none");
        assert_not_allowed(
            &err,
            "a recurring task needs a due date",
            "add every:none to stop it recurring",
        );
        let err = edit_err(&mut service, 1, "due:none every:day");
        assert_not_allowed(
            &err,
            "a recurring task needs a due date",
            "leave out due:none",
        );
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 1"));
    }

    #[test]
    fn due_none_with_every_none_clears_both() {
        let (_tmp, mut service) = service();
        add(&mut service, "x due:2026-10-20 every:week");
        edit(&mut service, 1, "due:none every:none");
        assert_eq!(get(&mut service, 1).schedule, Schedule::Unscheduled);
    }

    #[test]
    fn a_subtask_cannot_change_its_project() {
        let (_tmp, mut service) = service();
        family(&mut service);
        for mods in ["@x", "@none"] {
            let err = edit_err(&mut service, 2, mods);
            assert_not_allowed(
                &err,
                "task 2 is a subtask",
                "its project follows its parent; use --no-parent first",
            );
        }
    }

    #[test]
    fn a_subtask_cannot_recur() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let err = edit_err(&mut service, 2, "every:week");
        assert_not_allowed(&err, "subtasks cannot recur", "leave out every:");
    }

    #[test]
    fn a_refused_edit_creates_no_project_or_tag() {
        let (_tmp, mut service) = service();
        family(&mut service);
        edit_err(&mut service, 3, "@newproj +newtag");
        assert!(project_named(&mut service, "newproj").is_none());
        assert!(tag_named(&mut service, "newtag").is_none());
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 3"));
    }

    #[test]
    fn an_edit_that_changes_nothing_writes_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        assert!(edit(&mut service, 1, "p:h").changed);
        let report = edit(&mut service, 1, "p:h");
        assert!(!report.changed);
        assert_eq!(report.task, get(&mut service, 1));
        assert_eq!(service.undo().unwrap().as_deref(), Some("edit 1"));
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 1"));
    }

    #[test]
    fn a_parents_project_moves_its_subtasks() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let report = edit(&mut service, 1, "@b");
        assert_eq!(report.subtasks_moved, vec![sid(2), sid(3)]);
        for id in [2, 3] {
            assert_eq!(project_name(&get(&mut service, id)), Some("b"));
        }
        let report = edit(&mut service, 1, "@none");
        assert_eq!(report.subtasks_moved, vec![sid(2), sid(3)]);
        assert_eq!(get(&mut service, 2).project, None);
    }

    #[test]
    fn a_deleted_subtask_keeps_its_project() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let gone = add_under(&mut service, "gone", 1).unwrap();
        service.delete(&[sid(4)], false).unwrap();
        edit(&mut service, 1, "@b");
        let gone = service.store.read(|r| r.task(gone.id)).unwrap().unwrap();
        assert_eq!(project_name(&gone), Some("a"));
    }

    #[test]
    fn undo_restores_a_parent_and_its_moved_subtasks() {
        let (_tmp, mut service) = service();
        family(&mut service);
        edit(&mut service, 1, "@b");
        assert_eq!(service.undo().unwrap().as_deref(), Some("edit 1"));
        for id in 1..=3 {
            assert_eq!(project_name(&get(&mut service, id)), Some("a"), "{id}");
        }
    }

    #[test]
    fn a_done_task_can_be_edited() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        service.complete(&[sid(1)], false).unwrap();
        assert!(edit(&mut service, 1, "p:l").changed);
        let task = get(&mut service, 1);
        assert!(matches!(task.status, Status::Done { .. }));
        assert_eq!(task.priority, Some(Priority::Low));
    }

    #[test]
    fn an_unknown_or_deleted_task_is_not_found() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        let err = edit_err(&mut service, 99, "p:h");
        assert!(matches!(err, Error::TaskNotFound { id: 99 }), "{err:?}");
        service.delete(&[sid(1)], false).unwrap();
        let err = edit_err(&mut service, 1, "p:h");
        assert!(matches!(err, Error::TaskNotFound { id: 1 }), "{err:?}");
    }

    #[test]
    fn a_plain_word_is_refused() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        let err = edit_err(&mut service, 1, "hello");
        assert!(matches!(err, Error::UnexpectedWord { .. }), "{err:?}");
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 1"));
    }
}
