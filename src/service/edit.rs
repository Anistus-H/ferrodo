//! Editing a task with modifiers (`@work +urgent -old p:h due:fri every:none`)
//! and options (`--title`, `--note`, `--parent`, `--no-parent`).
//!
//! Every change is applied to a copy of the task and the result is checked
//! once, so modifiers that are only valid together (`due:none every:none`)
//! work. An edit that changes nothing writes nothing.

use jiff::civil::Date;

use super::{
    TaskService, check_parent, check_parent_project, ensure_tag, not_allowed, project_ref,
};
use crate::clock::Moment;
use crate::error::{Error, Result};
use crate::model::{ProjectRef, Recurrence, Schedule, ShortId, Task, TaskId, Title};
use crate::parse::{
    Change, EditChanges, RULE_HINT, TaskDraft, first_due, parse_edit, parse_line, parse_title,
};
use crate::store::Writer;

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
    /// ID with no live task (or `--parent` naming none),
    /// [`Error::NotAllowed`] for a change that would break a rule (a project
    /// or recurrence on a subtask, `due:none` on a recurring task, a parent
    /// that is done, a subtask or the task itself, a task with subtasks
    /// becoming one), and database errors. Nothing changes when it fails.
    pub fn edit(
        &mut self,
        id: ShortId,
        modifiers: &str,
        options: EditOptions,
    ) -> Result<EditReport> {
        let moment = self.clock.moment();
        let changes = parse_edit(modifiers, moment.today)?;
        let title = options.title.as_deref().map(parse_title).transpose()?;
        let notes = match options.notes {
            None => Change::Keep,
            Some(notes) if notes.trim().is_empty() => Change::Clear,
            Some(notes) => Change::Set(notes),
        };
        self.apply_edit(id, moment, |_| Plan {
            changes,
            title,
            notes,
            parent: options.parent,
        })
    }

    /// Replaces a task's title, project, tags, priority, due date and
    /// recurrence with the ones in `line` (quick-add syntax, as the TUI edit
    /// box shows [`edit_line`](crate::parse::edit_line)), as one undoable
    /// step. A field the line leaves out is cleared; a subtask keeps its
    /// parent's project. Notes and the parent are not touched. A line that
    /// matches the task writes nothing.
    ///
    /// # Errors
    ///
    /// The quick-add errors for `line`, and the same errors as
    /// [`TaskService::edit`] for the changes it makes (leaving out `due:` on
    /// a recurring task that keeps `every:` is refused). Nothing changes when
    /// it fails.
    pub fn replace(&mut self, id: ShortId, line: &str) -> Result<EditReport> {
        let moment = self.clock.moment();
        let (draft, due_written) = parse_line(line, moment.today)?;
        self.apply_edit(id, moment, |task| Plan {
            changes: differences(task, &draft, due_written),
            title: (draft.title != task.title).then(|| draft.title.clone()),
            notes: Change::Keep,
            parent: Change::Keep,
        })
    }

    /// Applies an edit built from the task as it is, inside one transaction.
    fn apply_edit(
        &mut self,
        id: ShortId,
        moment: Moment,
        plan: impl FnOnce(&Task) -> Plan,
    ) -> Result<EditReport> {
        let op = self.operation("edit", moment);
        self.store.write(&op, |w| {
            let original = w
                .reader()
                .task_by_short_id(id)?
                .ok_or(Error::TaskNotFound { id: id.get() })?;
            let Plan {
                changes,
                title,
                notes,
                parent,
            } = plan(&original);

            // Every rule is checked before anything is written (a new
            // project or tag is a write).
            let schedule = schedule(&original.schedule, &changes, moment.today)?;
            let moved = match parent {
                Change::Keep => Move::Stay,
                Change::Set(parent) => new_parent(w, &original, parent, &changes, &schedule)?,
                Change::Clear => Move::Out,
            };
            if original.parent.is_some() && matches!(moved, Move::Stay) {
                check_subtask(&original, &changes)?;
            }

            let mut task = original.clone();
            task.schedule = schedule;
            if let Some(title) = title {
                task.title = title;
            }
            match notes {
                Change::Keep => {}
                Change::Set(notes) => task.notes = Some(notes),
                Change::Clear => task.notes = None,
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
            match moved {
                Move::Stay => {}
                Move::Under { id, project } => {
                    task.parent = Some(id);
                    task.project = project;
                }
                Move::Out => task.parent = None,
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

/// One edit, as `edit` and `replace` build it.
struct Plan {
    changes: EditChanges,
    title: Option<Title>,
    notes: Change<String>,
    parent: Change<ShortId>,
}

/// The changes that turn `task` into `draft`. An unwritten `due:` removes
/// the date (a repeating task keeping `every:` is then refused), except
/// when `every:` is added to a task that doesn't repeat yet: it keeps its
/// date, or gets the one `every:` implies.
fn differences(task: &Task, draft: &TaskDraft, due_written: bool) -> EditChanges {
    fn change<T: PartialEq + Clone>(old: Option<&T>, new: Option<&T>) -> Change<T> {
        match new {
            _ if old == new => Change::Keep,
            Some(value) => Change::Set(value.clone()),
            None => Change::Clear,
        }
    }
    let old_project = task.project.as_ref().map(|project| &project.name);
    let project = match (&draft.project, old_project) {
        (Some(new), Some(old)) if new.as_str().eq_ignore_ascii_case(old.as_str()) => Change::Keep,
        // A subtask's project follows its parent; the edit line leaves it out.
        (None, _) if task.parent.is_some() => Change::Keep,
        (new, old) => change(old, new.as_ref()),
    };
    let old_due = task.schedule.due();
    let repeats = task.schedule.recurrence().is_some();
    let due = match (due_written, old_due) {
        (true, _) => change(old_due.as_ref(), draft.due.as_ref()),
        // Leaving `due:` out removes the date, unless the line only adds
        // `every:` to a dated task (the series starts on its date).
        (false, Some(_)) if repeats || draft.every.is_none() => Change::Clear,
        (false, _) => Change::Keep,
    };
    EditChanges {
        project,
        add_tags: draft.tags.difference(&task.tags).cloned().collect(),
        remove_tags: task.tags.difference(&draft.tags).cloned().collect(),
        priority: change(task.priority.as_ref(), draft.priority.as_ref()),
        due,
        every: change(
            task.schedule
                .recurrence()
                .map(|recurrence| &recurrence.rule),
            draft.every.as_ref(),
        ),
    }
}

/// What an edit does to the task's parent.
enum Move {
    /// No change (including `--parent` naming the current parent).
    Stay,
    /// Under this parent; the task takes its project (I3).
    Under {
        id: TaskId,
        project: Option<ProjectRef>,
    },
    /// Out of its parent (`--no-parent`); the task keeps its project.
    Out,
}

/// Checks a move of `task` under task `id`, on the task as it will be after
/// the edit: the parent is live, open and top-level, the task has no
/// subtasks (I2) and won't recur (I5), and an `@project` given with it is
/// the parent's (I3).
fn new_parent(
    w: &Writer<'_>,
    task: &Task,
    id: ShortId,
    changes: &EditChanges,
    schedule: &Schedule,
) -> Result<Move> {
    if id == task.short_id {
        return Err(not_allowed(
            "a task cannot be its own parent".to_string(),
            "pick another task",
        ));
    }
    if let Some(current) = task.parent {
        let named = w.reader().task_by_short_id(id)?;
        if named.is_some_and(|named| named.id == current) {
            return Ok(Move::Stay);
        }
    }
    let parent = check_parent(w, id)?;
    if !w.reader().subtasks(task.id)?.is_empty() {
        return Err(not_allowed(
            format!("task {} has subtasks", task.short_id.get()),
            "a task with subtasks cannot become a subtask",
        ));
    }
    if schedule.recurrence().is_some() {
        let hint = if matches!(changes.every, Change::Set(_)) {
            "leave out every:"
        } else {
            "add every:none to stop it recurring"
        };
        return Err(not_allowed("subtasks cannot recur".to_string(), hint));
    }
    check_parent_project(&parent, &changes.project)?;
    Ok(Move::Under {
        id: parent.id,
        project: parent.project,
    })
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
    use crate::parse::{edit_line, parse_rule};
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

    // ---- --parent / --no-parent ----------------------------------------

    /// `--parent n` for `Some(n)`, `--no-parent` for `None`.
    fn move_to(
        service: &mut TaskService,
        id: u64,
        mods: &str,
        parent: Option<u64>,
    ) -> Result<EditReport> {
        let options = EditOptions {
            parent: parent.map_or(Change::Clear, |n| Change::Set(sid(n))),
            ..EditOptions::default()
        };
        service.edit(sid(id), mods, options)
    }

    fn parent_of(service: &mut TaskService, id: u64) -> Option<u64> {
        let parent = get(service, id).parent?;
        let parent = service.store.read(|r| r.task(parent)).unwrap().unwrap();
        Some(parent.short_id.get())
    }

    #[test]
    fn moves_a_task_under_a_parent() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent @a");
        add(&mut service, "Child @b");
        let report = move_to(&mut service, 2, "", Some(1)).unwrap();
        assert!(report.changed);
        assert_eq!(parent_of(&mut service, 2), Some(1));
        assert_eq!(project_name(&get(&mut service, 2)), Some("a"));
    }

    #[test]
    fn a_task_cannot_be_its_own_parent() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        let err = move_to(&mut service, 1, "", Some(1)).unwrap_err();
        assert_not_allowed(&err, "a task cannot be its own parent", "pick another task");
    }

    #[test]
    fn a_task_with_subtasks_cannot_become_a_subtask() {
        let (_tmp, mut service) = service();
        family(&mut service);
        add(&mut service, "Other"); // 4
        let err = move_to(&mut service, 1, "", Some(4)).unwrap_err();
        assert_not_allowed(
            &err,
            "task 1 has subtasks",
            "a task with subtasks cannot become a subtask",
        );
    }

    #[test]
    fn the_new_parent_must_be_a_live_open_top_level_task() {
        let (_tmp, mut service) = service();
        family(&mut service); // 1 with 2, 3
        add(&mut service, "x"); // 4
        add(&mut service, "done"); // 5
        service.complete(&[sid(5)], false).unwrap();
        add(&mut service, "gone"); // 6
        service.delete(&[sid(6)], false).unwrap();

        let err = move_to(&mut service, 4, "", Some(2)).unwrap_err();
        assert_not_allowed(
            &err,
            "task 2 is a subtask",
            "subtasks cannot have subtasks; use its parent",
        );
        let err = move_to(&mut service, 4, "", Some(5)).unwrap_err();
        assert_not_allowed(&err, "parent 5 is done", "reopen it first");
        for missing in [99, 6] {
            let err = move_to(&mut service, 4, "", Some(missing)).unwrap_err();
            assert!(
                matches!(err, Error::TaskNotFound { id } if id == missing),
                "{err:?}"
            );
        }
        assert_eq!(parent_of(&mut service, 4), None);
    }

    #[test]
    fn a_recurring_task_cannot_become_a_subtask() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent");
        add(&mut service, "x every:week");
        let err = move_to(&mut service, 2, "", Some(1)).unwrap_err();
        assert_not_allowed(
            &err,
            "subtasks cannot recur",
            "add every:none to stop it recurring",
        );
        let err = move_to(&mut service, 2, "every:day", Some(1)).unwrap_err();
        assert_not_allowed(&err, "subtasks cannot recur", "leave out every:");
    }

    #[test]
    fn stopping_recurrence_and_moving_work_together() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent");
        add(&mut service, "x due:2026-10-20 every:week");
        move_to(&mut service, 2, "every:none", Some(1)).unwrap();
        let task = get(&mut service, 2);
        assert_eq!(parent_of(&mut service, 2), Some(1));
        assert_eq!(task.schedule, Schedule::Due(d("2026-10-20")));
    }

    #[test]
    fn a_project_given_with_a_parent_must_be_the_parents() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent @a");
        add(&mut service, "x");
        add(&mut service, "y");
        move_to(&mut service, 2, "@A", Some(1)).unwrap();
        assert_eq!(project_name(&get(&mut service, 2)), Some("a"));
        let reason = "a subtask is always in its parent's project (a)";
        for mods in ["@b", "@none"] {
            let err = move_to(&mut service, 3, mods, Some(1)).unwrap_err();
            assert_not_allowed(&err, reason, "leave out the @project");
        }
        assert!(project_named(&mut service, "b").is_none());
    }

    #[test]
    fn naming_the_current_parent_is_no_move() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent");
        add_under(&mut service, "child", 1).unwrap();
        service.complete(&[sid(1)], true).unwrap();
        let report = move_to(&mut service, 2, "", Some(1)).unwrap();
        assert!(!report.changed);
    }

    #[test]
    fn moves_a_subtask_to_another_parent() {
        let (_tmp, mut service) = service();
        family(&mut service); // 1 @a with 2, 3
        add(&mut service, "Other @b"); // 4
        move_to(&mut service, 2, "", Some(4)).unwrap();
        assert_eq!(parent_of(&mut service, 2), Some(4));
        assert_eq!(project_name(&get(&mut service, 2)), Some("b"));
    }

    #[test]
    fn promoting_a_subtask_keeps_its_project() {
        let (_tmp, mut service) = service();
        family(&mut service);
        move_to(&mut service, 2, "", None).unwrap();
        assert_eq!(parent_of(&mut service, 2), None);
        assert_eq!(project_name(&get(&mut service, 2)), Some("a"));
        edit(&mut service, 2, "@b"); // a top-level task again
        assert_eq!(project_name(&get(&mut service, 2)), Some("b"));
    }

    #[test]
    fn promoting_and_setting_a_project_work_together() {
        let (_tmp, mut service) = service();
        family(&mut service);
        move_to(&mut service, 3, "@b", None).unwrap();
        assert_eq!(parent_of(&mut service, 3), None);
        assert_eq!(project_name(&get(&mut service, 3)), Some("b"));
    }

    #[test]
    fn no_parent_on_a_top_level_task_changes_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        assert!(!move_to(&mut service, 1, "", None).unwrap().changed);
    }

    #[test]
    fn undo_puts_a_moved_task_back() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent @a");
        add(&mut service, "x @b");
        move_to(&mut service, 2, "", Some(1)).unwrap();
        assert_eq!(service.undo().unwrap().as_deref(), Some("edit 2"));
        assert_eq!(parent_of(&mut service, 2), None);
        assert_eq!(project_name(&get(&mut service, 2)), Some("b"));
    }

    // ---- replace (the TUI edit box) --------------------------------------

    fn replace(service: &mut TaskService, id: u64, line: &str) -> Result<EditReport> {
        service.replace(sid(id), line)
    }

    fn tag_names(task: &Task) -> Vec<&str> {
        task.tags.iter().map(TagName::as_str).collect()
    }

    #[test]
    fn replace_changes_every_field() {
        let (_tmp, mut service) = service();
        add(&mut service, "Old @work +b p:h");
        let line = "Renamed @home +a p:low due:2026-10-20 every:week";
        assert!(replace(&mut service, 1, line).unwrap().changed);
        let task = get(&mut service, 1);
        assert_eq!(task.title.as_str(), "Renamed");
        assert_eq!(project_name(&task), Some("home"));
        assert_eq!(tag_names(&task), ["a"]);
        assert_eq!(task.priority, Some(Priority::Low));
        let want = recurring("2026-10-20", "week", "2026-10-20");
        assert_eq!(task.schedule, want);
    }

    #[test]
    fn replace_clears_absent_fields() {
        let (_tmp, mut service) = service();
        add(&mut service, "Old @work +b p:h due:2026-10-20 every:week");
        replace(&mut service, 1, "Just a title").unwrap();
        let task = get(&mut service, 1);
        assert_eq!(task.title.as_str(), "Just a title");
        assert_eq!(task.project, None);
        assert!(task.tags.is_empty());
        assert_eq!(task.priority, None);
        assert_eq!(task.schedule, Schedule::Unscheduled);
    }

    #[test]
    fn replace_keeps_notes_and_parent() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.edit(sid(2), "", options(None, Some("n"))).unwrap();
        replace(&mut service, 2, "renamed +x").unwrap();
        let task = get(&mut service, 2);
        assert_eq!(task.title.as_str(), "renamed");
        assert_eq!(task.notes.as_deref(), Some("n"));
        assert_eq!(parent_of(&mut service, 2), Some(1));
        assert_eq!(project_name(&task), Some("a"));
    }

    #[test]
    fn replace_is_one_undo_step() {
        let (_tmp, mut service) = service();
        let before = add(&mut service, "Old @work +b p:h due:2026-10-20");
        replace(&mut service, 1, "New @home +c due:2026-10-21 every:mon").unwrap();
        assert_eq!(service.undo().unwrap().as_deref(), Some("edit 1"));
        assert_eq!(get(&mut service, 1), before);
    }

    #[test]
    fn replace_of_the_edit_line_changes_nothing() {
        let (_tmp, mut service) = service();
        family(&mut service); // 1 @a with subtasks 2, 3
        add(&mut service, r"Call \@home about \+1 and \p:x +t p:m"); // 4
        let mut rent = add(&mut service, "Pay rent @home due:2026-10-15 every:month"); // 5
        rent.schedule = recurring("2026-11-15", "month", "2026-10-15");
        save(&mut service, &rent);
        for id in [1, 2, 4, 5] {
            let task = get(&mut service, id);
            let report = replace(&mut service, id, &edit_line(&task)).unwrap();
            assert!(!report.changed, "{id}: {}", edit_line(&task));
            assert_eq!(get(&mut service, id), task);
        }
        // Nothing was written: the last step is still the test's own save.
        assert_eq!(service.undo().unwrap().as_deref(), Some("test"));
    }

    #[test]
    fn replace_refuses_a_project_on_a_subtask() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let err = replace(&mut service, 2, "first @x").unwrap_err();
        assert_not_allowed(
            &err,
            "task 2 is a subtask",
            "its project follows its parent; use --no-parent first",
        );
        // Its own project, in any case, is no change.
        assert!(!replace(&mut service, 2, "first @A").unwrap().changed);
    }

    #[test]
    fn replace_dropping_due_of_a_repeating_task_is_refused() {
        let (_tmp, mut service) = service();
        let before = add(&mut service, "Pay rent due:2026-10-15 every:month");
        let err = replace(&mut service, 1, "Pay rent every:month").unwrap_err();
        assert!(matches!(err, Error::NotAllowed { .. }), "{err:?}");
        assert_eq!(err.to_string(), "a recurring task needs a due date");
        assert_eq!(get(&mut service, 1), before);
    }

    #[test]
    fn replace_dropping_every_keeps_the_due_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "Pay rent due:2026-10-15 every:month");
        replace(&mut service, 1, "Pay rent due:2026-10-15").unwrap();
        let task = get(&mut service, 1);
        assert_eq!(task.schedule, Schedule::Due(d("2026-10-15")));
    }

    #[test]
    fn replace_adding_every_to_a_dated_task_keeps_its_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "Pay rent due:2026-10-15");
        add(&mut service, "Call mum due:2026-10-15");
        replace(&mut service, 1, "Pay rent every:month").unwrap();
        let want = recurring("2026-10-15", "month", "2026-10-15");
        assert_eq!(get(&mut service, 1).schedule, want);
        // Without every:, leaving out due: still removes the date.
        replace(&mut service, 2, "Call mum").unwrap();
        assert_eq!(get(&mut service, 2).schedule, Schedule::Unscheduled);
    }

    #[test]
    fn replace_adding_every_to_an_undated_task_implies_the_date() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        replace(&mut service, 1, "x every:week").unwrap();
        let want = recurring("2026-10-09", "week", "2026-10-09");
        assert_eq!(get(&mut service, 1).schedule, want);
    }

    #[test]
    fn replace_reports_a_bad_line() {
        let (_tmp, mut service) = service();
        add(&mut service, "x");
        let err = replace(&mut service, 1, "x p:zz").unwrap_err();
        assert!(matches!(err, Error::InvalidToken { .. }), "{err:?}");
        let err = replace(&mut service, 9, "x").unwrap_err();
        assert!(matches!(err, Error::TaskNotFound { id: 9 }), "{err:?}");
    }
}
