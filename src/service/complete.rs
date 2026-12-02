//! Completing and reopening tasks, with the parent/subtask rules.
//!
//! Tasks that are already in the asked-for state are reported, not changed,
//! so running a command twice is harmless. If nothing changes, nothing is
//! written to the undo log.

use std::collections::HashSet;

use jiff::civil::Date;
use jiff::{Span, Timestamp};

use super::{TaskService, ensure_tag};
use crate::clock::Moment;
use crate::error::{Error, Result};
use crate::model::{Schedule, ShortId, Status, Task, TaskId};
use crate::recur::next_due;
use crate::store::Writer;

/// What [`TaskService::complete`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompleteReport {
    /// The requested tasks that are now done, in the order asked for.
    pub completed: Vec<ShortId>,
    /// Open subtasks completed along with their parent (`force`), as
    /// `(parent, subtask)`: parents in request order, subtasks oldest first.
    pub subtasks_completed: Vec<(ShortId, ShortId)>,
    /// Parents completed because their last open subtask was
    /// (`auto_complete_parent`).
    pub parents_completed: Vec<ShortId>,
    /// Requested tasks that were already done; left as they are.
    pub already_done: Vec<ShortId>,
    /// The next instance of each recurring task completed (§9.3), in the
    /// order they were created.
    pub next: Vec<NextInstance>,
    /// Recurring tasks completed with no date left in their series (it
    /// would be after 9999-12-31); nothing was created for them.
    pub series_ended: Vec<ShortId>,
}

/// The task created when a recurring task was completed, for the message
/// `completed 12; next: 31 due 2026-10-13`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextInstance {
    /// The recurring task that was completed.
    pub completed: ShortId,
    /// Its next instance.
    pub next: ShortId,
    /// When the next instance is due.
    pub due: Date,
}

impl TaskService {
    /// Completes tasks, all in one undoable step.
    ///
    /// A parent with open subtasks that are not in `ids` is refused unless
    /// `force` is set, which completes those subtasks too. With
    /// `auto_complete_parent`, a parent whose last open subtask is completed
    /// is completed as well.
    ///
    /// # Errors
    ///
    /// [`Error::TaskNotFound`] for an ID with no live task,
    /// [`Error::Refused`] for a parent with open subtasks without `force`,
    /// and database errors. Nothing changes when it fails.
    pub fn complete(&mut self, ids: &[ShortId], force: bool) -> Result<CompleteReport> {
        let moment = self.clock.moment();
        let auto = self.settings.auto_complete_parent;
        let op = self.operation("complete", moment);
        self.store.write(&op, |w| {
            let mut report = CompleteReport::default();
            let (done, open): (Vec<Task>, Vec<Task>) = load(w, ids)?
                .into_iter()
                .partition(|task| task.status.is_done());
            report.already_done = done.iter().map(|task| task.short_id).collect();

            // Check every parent before changing anything.
            let requested: HashSet<TaskId> = open.iter().map(|task| task.id).collect();
            let mut extra = Vec::new();
            for task in &open {
                let blocking: Vec<Task> = w
                    .reader()
                    .subtasks(task.id)?
                    .into_iter()
                    .filter(|sub| !sub.status.is_done() && !requested.contains(&sub.id))
                    .collect();
                if blocking.is_empty() {
                    continue;
                }
                if !force {
                    let n = blocking.len();
                    let noun = if n == 1 { "subtask" } else { "subtasks" };
                    return Err(Error::Refused {
                        reason: format!("task {} has {n} open {noun}", task.short_id.get()),
                        hint: "use --force to complete them too",
                    });
                }
                extra.extend(blocking.into_iter().map(|sub| (task.short_id, sub)));
            }

            // Recurring tasks as they were before completing, to spawn
            // their next instances once everything else is done.
            let mut recurring = Vec::new();
            let mut parents = Vec::new();
            for task in open {
                report.completed.push(task.short_id);
                parents.extend(task.parent);
                if task.schedule.recurrence().is_some() {
                    recurring.push(task.clone());
                }
                mark_done(w, task, moment.now)?;
            }
            for (parent, sub) in extra {
                report.subtasks_completed.push((parent, sub.short_id));
                mark_done(w, sub, moment.now)?;
            }
            if auto {
                let mut seen = HashSet::new();
                for parent in parents.into_iter().filter(|id| seen.insert(*id)) {
                    if let Some(parent) = completable_parent(w, parent)? {
                        report.parents_completed.push(parent.short_id);
                        if parent.schedule.recurrence().is_some() {
                            recurring.push(parent.clone());
                        }
                        mark_done(w, parent, moment.now)?;
                    }
                }
            }
            for task in &recurring {
                match spawn_next(w, task, moment)? {
                    Some(next) => report.next.push(next),
                    None => report.series_ended.push(task.short_id),
                }
            }
            if !report.completed.is_empty() {
                w.set_description(format!("complete {}", joined(&report.completed)));
            }
            Ok(report)
        })
    }
}

/// What [`TaskService::reopen`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReopenReport {
    /// The requested tasks that are open again, in the order asked for.
    pub reopened: Vec<ShortId>,
    /// Done parents reopened because a subtask was: `(parent, subtask)`,
    /// for the message `reopened 4 (parent of 7)`.
    pub parents_reopened: Vec<(ShortId, ShortId)>,
    /// Requested tasks that were already open; left as they are.
    pub already_open: Vec<ShortId>,
}

impl TaskService {
    /// Reopens done tasks, all in one undoable step. Reopening a subtask
    /// whose parent is done reopens the parent too, because a done parent
    /// never has open subtasks (I4). A reopened parent's subtasks stay as
    /// they are.
    ///
    /// # Errors
    ///
    /// [`Error::TaskNotFound`] for an ID with no live task, and database
    /// errors. Nothing changes when it fails.
    pub fn reopen(&mut self, ids: &[ShortId]) -> Result<ReopenReport> {
        let moment = self.clock.moment();
        let op = self.operation("reopen", moment);
        self.store.write(&op, |w| {
            let mut report = ReopenReport::default();
            let (done, open): (Vec<Task>, Vec<Task>) = load(w, ids)?
                .into_iter()
                .partition(|task| task.status.is_done());
            report.already_open = open.iter().map(|task| task.short_id).collect();

            let requested: HashSet<TaskId> = done.iter().map(|task| task.id).collect();
            let mut parents_done = HashSet::new();
            for task in done {
                report.reopened.push(task.short_id);
                let (child, parent) = (task.short_id, task.parent);
                mark_open(w, task, moment.now)?;
                let Some(parent) = parent.filter(|id| !requested.contains(id)) else {
                    continue;
                };
                if parents_done.contains(&parent) {
                    continue;
                }
                let parent = w.reader().task(parent)?;
                if let Some(parent) = parent.filter(|p| p.status.is_done()) {
                    parents_done.insert(parent.id);
                    report.parents_reopened.push((parent.short_id, child));
                    mark_open(w, parent, moment.now)?;
                }
            }
            if !report.reopened.is_empty() {
                w.set_description(format!("reopen {}", joined(&report.reopened)));
            }
            Ok(report)
        })
    }
}

/// The live tasks for `ids`, in order, each ID once.
pub(super) fn load(w: &Writer<'_>, ids: &[ShortId]) -> Result<Vec<Task>> {
    let mut seen = HashSet::new();
    let mut tasks = Vec::new();
    for &id in ids.iter().filter(|id| seen.insert(**id)) {
        let task = w
            .reader()
            .task_by_short_id(id)?
            .ok_or(Error::TaskNotFound { id: id.get() })?;
        tasks.push(task);
    }
    Ok(tasks)
}

/// Creates the next instance of the recurring task `done` (as it was before
/// it was completed): the first date of its series after both its due date
/// and today (§9.3). `None` if the series has no date left before
/// 9999-12-31, or if `done` does not recur.
fn spawn_next(w: &mut Writer<'_>, done: &Task, moment: Moment) -> Result<Option<NextInstance>> {
    let Schedule::Recurring { due, recurrence } = done.schedule else {
        return Ok(None);
    };
    let Some(next_due) = next_due(recurrence, due, moment.today) else {
        return Ok(None);
    };
    // A tag row may have been removed since; links need a live tag.
    for tag in &done.tags {
        ensure_tag(w, tag, moment.now)?;
    }
    let next = Task {
        id: TaskId::generate(moment.now),
        short_id: w.next_short_id()?,
        title: done.title.clone(),
        notes: done.notes.clone(),
        status: Status::Open,
        priority: done.priority,
        schedule: Schedule::Recurring {
            due: next_due,
            recurrence,
        },
        project: done.project.clone(),
        tags: done.tags.clone(),
        parent: None,
        created_at: moment.now,
        updated_at: moment.now,
        deleted_at: None,
    };
    w.insert_task(&next)?;
    copy_subtasks(w, done, &next, next_due - due, moment)?;
    Ok(Some(NextInstance {
        completed: done.short_id,
        next: next.short_id,
        due: next_due,
    }))
}

/// Copies every live subtask of `done` under `next` as an open subtask
/// (§9.3), oldest first, each due date moved by `shift` like the parent's.
fn copy_subtasks(
    w: &mut Writer<'_>,
    done: &Task,
    next: &Task,
    shift: Span,
    moment: Moment,
) -> Result<()> {
    for sub in w.reader().subtasks(done.id)? {
        for tag in &sub.tags {
            ensure_tag(w, tag, moment.now)?;
        }
        // A subtask never recurs (I5); a due date moved past 9999-12-31 is
        // dropped rather than blocking the completion.
        let schedule = sub
            .schedule
            .due()
            .and_then(|due| due.checked_add(shift).ok())
            .map_or(Schedule::Unscheduled, Schedule::Due);
        let copy = Task {
            id: TaskId::generate(moment.now),
            short_id: w.next_short_id()?,
            title: sub.title,
            notes: sub.notes,
            status: Status::Open,
            priority: sub.priority,
            schedule,
            project: next.project.clone(), // I3
            tags: sub.tags,
            parent: Some(next.id),
            created_at: moment.now,
            updated_at: moment.now,
            deleted_at: None,
        };
        w.insert_task(&copy)?;
    }
    Ok(())
}

/// The parent, if it is live, still open and all its live subtasks are done.
fn completable_parent(w: &Writer<'_>, id: TaskId) -> Result<Option<Task>> {
    let reader = w.reader();
    let Some(parent) = reader.task(id)? else {
        return Ok(None);
    };
    if parent.deleted_at.is_some() || parent.status.is_done() {
        return Ok(None);
    }
    let all_done = reader.subtasks(id)?.iter().all(|sub| sub.status.is_done());
    Ok(all_done.then_some(parent))
}

fn mark_done(w: &mut Writer<'_>, mut task: Task, now: Timestamp) -> Result<()> {
    task.status = Status::Done { completed_at: now };
    task.updated_at = now;
    w.update_task(&task)
}

fn mark_open(w: &mut Writer<'_>, mut task: Task, now: Timestamp) -> Result<()> {
    task.status = Status::Open;
    task.updated_at = now;
    w.update_task(&task)
}

/// `[3, 4]` → `"3 4"`, for undo descriptions.
pub(super) fn joined(ids: &[ShortId]) -> String {
    ids.iter()
        .map(|id| id.get().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::model::{Priority, Recurrence};
    use crate::model::{ShortId, Status};
    use crate::service::test_support::*;
    use crate::service::{AddOptions, Settings};

    fn ids(list: &[u64]) -> Vec<ShortId> {
        list.iter().map(|&n| ShortId::new(n).unwrap()).collect()
    }

    fn is_done(service: &mut TaskService, id: u64) -> bool {
        by_short_id(service, id).unwrap().status.is_done()
    }

    /// Task 1 with open subtasks 2 and 3.
    fn family(service: &mut TaskService) {
        add(service, "Parent");
        add_under(service, "first", 1).unwrap();
        add_under(service, "second", 1).unwrap();
    }

    #[test]
    fn completes_tasks() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        add(&mut service, "b");
        let report = service.complete(&ids(&[1, 2]), false).unwrap();
        assert_eq!(report.completed, ids(&[1, 2]));
        let task = by_short_id(&mut service, 1).unwrap();
        assert_eq!(
            task.status,
            Status::Done {
                completed_at: now()
            }
        );
        assert_eq!(task.updated_at, now());
    }

    #[test]
    fn an_unknown_id_changes_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        service.undo().unwrap(); // empty the log: the add is undone
        add(&mut service, "b");
        let err = service.complete(&ids(&[2, 99]), false).unwrap_err();
        assert!(matches!(err, Error::TaskNotFound { id: 99 }), "{err:?}");
        assert!(!is_done(&mut service, 2));
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 2"));
    }

    #[test]
    fn a_deleted_task_is_not_found() {
        let (_tmp, mut service) = service();
        let mut task = add(&mut service, "a");
        task.deleted_at = Some(now());
        save(&mut service, &task);
        let err = service.complete(&ids(&[1]), false).unwrap_err();
        assert!(matches!(err, Error::TaskNotFound { id: 1 }), "{err:?}");
    }

    #[test]
    fn repeated_ids_count_once() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        add(&mut service, "b");
        let report = service.complete(&ids(&[1, 1, 2]), false).unwrap();
        assert_eq!(report.completed, ids(&[1, 2]));
        assert_eq!(service.undo().unwrap().as_deref(), Some("complete 1 2"));
    }

    #[test]
    fn already_done_tasks_are_reported_not_changed() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        add(&mut service, "b");
        service.complete(&ids(&[1]), false).unwrap();
        let report = service.complete(&ids(&[1, 2]), false).unwrap();
        assert_eq!(report.completed, ids(&[2]));
        assert_eq!(report.already_done, ids(&[1]));
    }

    #[test]
    fn nothing_to_do_logs_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        service.complete(&ids(&[1]), false).unwrap();
        let report = service.complete(&ids(&[1]), false).unwrap();
        assert_eq!(report.completed, ids(&[]));
        assert_eq!(report.already_done, ids(&[1]));
        assert_eq!(service.undo().unwrap().as_deref(), Some("complete 1"));
    }

    #[test]
    fn a_parent_with_open_subtasks_needs_force() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let err = service.complete(&ids(&[1]), false).unwrap_err();
        assert_eq!(err.to_string(), "task 1 has 2 open subtasks");
        assert_eq!(err.hint(), Some("use --force to complete them too"));
        assert_eq!(err.exit_code(), 4);
        assert!(!is_done(&mut service, 1));

        let report = service.complete(&ids(&[1]), true).unwrap();
        assert_eq!(report.completed, ids(&[1]));
        assert_eq!(report.subtasks_completed, pairs(&[(1, 2), (1, 3)]));
        assert!(is_done(&mut service, 2) && is_done(&mut service, 3));
    }

    #[test]
    fn listed_subtasks_do_not_block_their_parent() {
        for order in [[2, 3, 1], [1, 2, 3], [3, 1, 2]] {
            let (_tmp, mut service) = service();
            family(&mut service);
            let report = service.complete(&ids(&order), false).unwrap();
            assert_eq!(report.completed, ids(&order));
            assert_eq!(report.subtasks_completed, pairs(&[]));
        }
    }

    #[test]
    fn only_open_live_subtasks_count() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.complete(&ids(&[2]), false).unwrap();
        let err = service.complete(&ids(&[1]), false).unwrap_err();
        assert_eq!(err.to_string(), "task 1 has 1 open subtask");

        let mut third = by_short_id(&mut service, 3).unwrap();
        third.deleted_at = Some(now());
        save(&mut service, &third);
        assert_eq!(
            service.complete(&ids(&[1]), false).unwrap().completed,
            ids(&[1])
        );
    }

    fn auto() -> Settings {
        Settings {
            auto_complete_parent: true,
            ..Settings::default()
        }
    }

    #[test]
    fn the_last_subtask_completes_the_parent_when_enabled() {
        let (_tmp, mut service) = service_with(auto());
        family(&mut service);
        let first = service.complete(&ids(&[2]), false).unwrap();
        assert_eq!(first.parents_completed, ids(&[]));
        let last = service.complete(&ids(&[3]), false).unwrap();
        assert_eq!(last.parents_completed, ids(&[1]));
        assert!(is_done(&mut service, 1));
    }

    #[test]
    fn the_parent_stays_open_when_disabled() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let report = service.complete(&ids(&[2, 3]), false).unwrap();
        assert_eq!(report.parents_completed, ids(&[]));
        assert!(!is_done(&mut service, 1));
    }

    #[test]
    fn a_listed_parent_is_not_also_auto_completed() {
        let (_tmp, mut service) = service_with(auto());
        family(&mut service);
        service.complete(&ids(&[2]), false).unwrap();
        let report = service.complete(&ids(&[3, 1]), false).unwrap();
        assert_eq!(report.completed, ids(&[3, 1]));
        assert_eq!(report.parents_completed, ids(&[]));
    }

    #[test]
    fn deleted_subtasks_do_not_hold_back_auto_complete() {
        let (_tmp, mut service) = service_with(auto());
        family(&mut service);
        let mut third = by_short_id(&mut service, 3).unwrap();
        third.deleted_at = Some(now());
        save(&mut service, &third);
        let report = service.complete(&ids(&[2]), false).unwrap();
        assert_eq!(report.parents_completed, ids(&[1]));
    }

    #[test]
    fn undo_reopens_everything_one_complete_did() {
        let (_tmp, mut service) = service_with(auto());
        family(&mut service);
        service.complete(&ids(&[2, 3]), false).unwrap();
        assert!(is_done(&mut service, 1));
        assert_eq!(service.undo().unwrap().as_deref(), Some("complete 2 3"));
        for id in 1..=3 {
            assert!(!is_done(&mut service, id), "{id}");
        }
    }

    // ---- recurring tasks -------------------------------------------------

    fn instance(completed: u64, next: u64, due: &str) -> NextInstance {
        NextInstance {
            completed: ShortId::new(completed).unwrap(),
            next: ShortId::new(next).unwrap(),
            due: d(due),
        }
    }

    /// The due date and recurrence of a recurring task.
    fn recurring(service: &mut TaskService, id: u64) -> (Date, Recurrence) {
        match by_short_id(service, id).unwrap().schedule {
            Schedule::Recurring { due, recurrence } => (due, recurrence),
            other => panic!("task {id} does not recur: {other:?}"),
        }
    }

    fn complete_one(service: &mut TaskService, id: u64) -> CompleteReport {
        service.complete(&ids(&[id]), false).unwrap()
    }

    #[test]
    fn spawns_the_next_instance() {
        let (_tmp, mut service) = service();
        let options = AddOptions {
            notes: Some("agenda".to_string()),
            ..AddOptions::default()
        };
        let old = service
            .add(
                "Standup @work +daily p:h every:week due:2026-10-09",
                options,
            )
            .unwrap();
        let report = complete_one(&mut service, 1);
        assert_eq!(report.next, vec![instance(1, 2, "2026-10-16")]);
        assert_eq!(report.series_ended, ids(&[]));
        let new = by_short_id(&mut service, 2).unwrap();
        assert_ne!(new.id, old.id);
        assert_eq!(
            (
                &new.title,
                &new.notes,
                &new.project,
                &new.tags,
                new.priority
            ),
            (
                &old.title,
                &old.notes,
                &old.project,
                &old.tags,
                old.priority
            )
        );
        let (due, recurrence) = recurring(&mut service, 2);
        assert_eq!(due, d("2026-10-16"));
        assert_eq!(recurrence, old.schedule.recurrence().copied().unwrap());
        assert_eq!(recurrence.anchor, d("2026-10-09"));
        assert_eq!(new.status, Status::Open);
        assert_eq!(new.parent, None);
        assert_eq!((new.created_at, new.updated_at), (now(), now()));
        assert!(is_done(&mut service, 1));
    }

    #[test]
    fn late_skips_missed_dates() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:day due:2026-10-01");
        assert_eq!(
            complete_one(&mut service, 1).next,
            vec![instance(1, 2, "2026-10-10")]
        );
    }

    #[test]
    fn early_goes_one_period() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:week due:2026-10-20");
        assert_eq!(
            complete_one(&mut service, 1).next,
            vec![instance(1, 2, "2026-10-27")]
        );
    }

    #[test]
    fn the_anchor_carries_over() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:month due:2026-01-31");
        assert_eq!(
            complete_one(&mut service, 1).next,
            vec![instance(1, 2, "2026-10-31")]
        );
        assert_eq!(recurring(&mut service, 2).1.anchor, d("2026-01-31"));
        assert_eq!(
            complete_one(&mut service, 2).next,
            vec![instance(2, 3, "2026-11-30")]
        );
    }

    #[test]
    fn several_in_one_call() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:day due:today");
        add(&mut service, "b");
        add(&mut service, "c every:week due:today");
        let report = service.complete(&ids(&[3, 2, 1]), false).unwrap();
        assert_eq!(report.completed, ids(&[3, 2, 1]));
        assert_eq!(
            report.next,
            vec![instance(3, 4, "2026-10-16"), instance(1, 5, "2026-10-10")]
        );
    }

    #[test]
    fn one_spawn_per_task() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:week due:today");
        let report = service.complete(&ids(&[1, 1]), false).unwrap();
        assert_eq!(report.next, vec![instance(1, 2, "2026-10-16")]);
        assert_eq!(by_short_id(&mut service, 3), None);
    }

    #[test]
    fn already_done_spawns_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:week due:today");
        complete_one(&mut service, 1);
        let report = complete_one(&mut service, 1);
        assert_eq!(report.next, vec![]);
        assert_eq!(report.already_done, ids(&[1]));
        assert_eq!(by_short_id(&mut service, 3), None);
    }

    #[test]
    fn the_series_can_end() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:year due:9999-06-01");
        let report = complete_one(&mut service, 1);
        assert_eq!(report.series_ended, ids(&[1]));
        assert_eq!(report.next, vec![]);
        assert_eq!(by_short_id(&mut service, 2), None);
        assert!(is_done(&mut service, 1));
    }

    #[test]
    fn undo_removes_the_instance() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:week due:today");
        complete_one(&mut service, 1);
        assert_eq!(service.undo().unwrap().as_deref(), Some("complete 1"));
        assert!(!is_done(&mut service, 1));
        assert_eq!(by_short_id(&mut service, 2), None);
        assert_eq!(add(&mut service, "x").short_id.get(), 3);
    }

    #[test]
    fn reopen_keeps_the_instance() {
        let (_tmp, mut service) = service();
        add(&mut service, "a every:week due:today");
        complete_one(&mut service, 1);
        service.reopen(&ids(&[1])).unwrap();
        assert!(!is_done(&mut service, 2));
        assert_eq!(
            complete_one(&mut service, 1).next,
            vec![instance(1, 3, "2026-10-16")]
        );
    }

    // ---- subtasks of a recurring parent -------------------------------------

    /// The live subtasks of task `id`, oldest first, as short IDs.
    fn kids(service: &mut TaskService, id: u64) -> Vec<Task> {
        let parent = by_short_id(service, id).unwrap();
        service.store.read(|r| r.subtasks(parent.id)).unwrap()
    }

    fn short_ids(tasks: &[Task]) -> Vec<u64> {
        tasks.iter().map(|t| t.short_id.get()).collect()
    }

    /// 1 "Weekly report" @work, weekly from 2026-10-09, with subtasks
    /// 2 (due 10-08, +data, p:l), 3 (no due date) and 4 (deleted).
    fn weekly_report(service: &mut TaskService) {
        add(service, "Weekly report @work every:week due:2026-10-09");
        add_under(service, "collect numbers due:2026-10-08 +data p:l", 1).unwrap();
        add_under(service, "write it", 1).unwrap();
        add_under(service, "old", 1).unwrap();
        service.delete(&ids(&[4]), false).unwrap();
    }

    #[test]
    fn subtasks_are_copied_open() {
        let (_tmp, mut service) = service();
        weekly_report(&mut service);
        let report = service.complete(&ids(&[1]), true).unwrap();
        assert_eq!(report.next, vec![instance(1, 5, "2026-10-16")]);
        let next = by_short_id(&mut service, 5).unwrap();
        let copies = kids(&mut service, 5);
        assert_eq!(short_ids(&copies), [6, 7]);
        let (collect, write) = (&copies[0], &copies[1]);
        assert_eq!(collect.title.as_str(), "collect numbers");
        assert_eq!(collect.schedule, Schedule::Due(d("2026-10-15")));
        assert_eq!(collect.tags, by_short_id(&mut service, 2).unwrap().tags);
        assert_eq!(collect.priority, Some(Priority::Low));
        assert_eq!(write.schedule, Schedule::Unscheduled);
        for copy in &copies {
            assert_eq!(copy.status, Status::Open);
            assert_eq!(copy.parent, Some(next.id)); // I1: 5 is top-level
            assert_eq!(copy.project, next.project); // I3
            assert_eq!(copy.schedule.recurrence(), None); // I5
            assert_eq!((copy.created_at, copy.updated_at), (now(), now()));
        }
        assert_eq!(next.parent, None);
        assert_eq!(by_short_id(&mut service, 8), None); // 4 was not copied
        assert!(is_done(&mut service, 2) && is_done(&mut service, 3));
    }

    #[test]
    fn done_subtasks_are_copied_open() {
        let (_tmp, mut service) = service();
        weekly_report(&mut service);
        service.complete(&ids(&[2, 3]), false).unwrap();
        service.complete(&ids(&[1]), false).unwrap();
        let copies = kids(&mut service, 5);
        assert_eq!(short_ids(&copies), [6, 7]);
        assert!(copies.iter().all(|t| t.status == Status::Open));
    }

    #[test]
    fn the_due_date_moves_with_the_parent() {
        let (_tmp, mut service) = service();
        add(&mut service, "p every:month due:2026-01-31");
        add_under(&mut service, "s due:2026-01-30", 1).unwrap();
        let report = service.complete(&ids(&[1]), true).unwrap();
        assert_eq!(report.next, vec![instance(1, 3, "2026-10-31")]);
        let copy = by_short_id(&mut service, 4).unwrap();
        assert_eq!(copy.schedule, Schedule::Due(d("2026-10-30")));
    }

    #[test]
    fn a_listed_subtask_is_copied_once() {
        let (_tmp, mut service) = service();
        add(&mut service, "p every:week due:today");
        add_under(&mut service, "s", 1).unwrap();
        let report = service.complete(&ids(&[2, 1]), false).unwrap();
        assert_eq!(report.next, vec![instance(1, 3, "2026-10-16")]);
        assert_eq!(short_ids(&kids(&mut service, 3)), [4]);
        assert_eq!(by_short_id(&mut service, 5), None);
    }

    #[test]
    fn an_auto_completed_parent_spawns() {
        let settings = Settings {
            auto_complete_parent: true,
            ..Settings::default()
        };
        let (_tmp, mut service) = service_with(settings);
        add(&mut service, "R every:week due:today");
        add_under(&mut service, "s", 1).unwrap();
        let report = service.complete(&ids(&[2]), false).unwrap();
        assert_eq!(report.parents_completed, ids(&[1]));
        assert_eq!(report.next, vec![instance(1, 3, "2026-10-16")]);
        let copies = kids(&mut service, 3);
        assert_eq!(short_ids(&copies), [4]);
        assert_eq!(copies[0].title.as_str(), "s");
        assert_eq!(copies[0].status, Status::Open);
    }

    #[test]
    fn a_moved_due_date_past_9999_is_dropped() {
        let (_tmp, mut service) = service();
        add(&mut service, "p every:year due:9998-06-01");
        add_under(&mut service, "s due:9999-12-30", 1).unwrap();
        let report = service.complete(&ids(&[1]), true).unwrap();
        assert_eq!(report.next, vec![instance(1, 3, "9999-06-01")]);
        let copy = by_short_id(&mut service, 4).unwrap();
        assert_eq!(copy.schedule, Schedule::Unscheduled);
    }

    #[test]
    fn undo_removes_the_copies() {
        let (_tmp, mut service) = service();
        weekly_report(&mut service);
        service.complete(&ids(&[1]), true).unwrap();
        assert_eq!(service.undo().unwrap().as_deref(), Some("complete 1"));
        for id in 5..=7 {
            assert_eq!(by_short_id(&mut service, id), None, "{id}");
        }
        for id in 1..=3 {
            assert!(!is_done(&mut service, id), "{id}");
        }
    }

    // ---- reopen ----------------------------------------------------------

    fn pairs(list: &[(u64, u64)]) -> Vec<(ShortId, ShortId)> {
        list.iter()
            .map(|&(a, b)| (ShortId::new(a).unwrap(), ShortId::new(b).unwrap()))
            .collect()
    }

    #[test]
    fn reopens_tasks() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        service.complete(&ids(&[1]), false).unwrap();
        let report = service.reopen(&ids(&[1])).unwrap();
        assert_eq!(report.reopened, ids(&[1]));
        let task = by_short_id(&mut service, 1).unwrap();
        assert_eq!((task.status, task.updated_at), (Status::Open, now()));
    }

    #[test]
    fn open_tasks_are_reported_not_changed() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        let report = service.reopen(&ids(&[1])).unwrap();
        assert_eq!(report.reopened, ids(&[]));
        assert_eq!(report.already_open, ids(&[1]));
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 1"));
    }

    #[test]
    fn reopen_of_an_unknown_id_fails() {
        let (_tmp, mut service) = service();
        let err = service.reopen(&ids(&[99])).unwrap_err();
        assert!(matches!(err, Error::TaskNotFound { id: 99 }), "{err:?}");
    }

    #[test]
    fn reopening_a_subtask_reopens_its_done_parent() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.complete(&ids(&[1]), true).unwrap();
        let report = service.reopen(&ids(&[2])).unwrap();
        assert_eq!(report.reopened, ids(&[2]));
        assert_eq!(report.parents_reopened, pairs(&[(1, 2)]));
        assert!(!is_done(&mut service, 1));
        assert!(is_done(&mut service, 3));
    }

    #[test]
    fn a_parent_is_reopened_once() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.complete(&ids(&[1]), true).unwrap();
        let report = service.reopen(&ids(&[2, 3])).unwrap();
        assert_eq!(report.parents_reopened, pairs(&[(1, 2)]));
    }

    #[test]
    fn reopening_a_parent_leaves_its_subtasks() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.complete(&ids(&[1]), true).unwrap();
        service.reopen(&ids(&[1])).unwrap();
        assert!(is_done(&mut service, 2) && is_done(&mut service, 3));
    }

    #[test]
    fn a_listed_parent_is_not_reported_twice() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.complete(&ids(&[1]), true).unwrap();
        for order in [[1, 2], [2, 1]] {
            service.complete(&ids(&[1]), true).unwrap();
            let report = service.reopen(&ids(&order)).unwrap();
            assert_eq!(report.reopened, ids(&order));
            assert_eq!(report.parents_reopened, pairs(&[]));
        }
    }

    #[test]
    fn undo_of_reopen_puts_both_back() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.complete(&ids(&[1]), true).unwrap();
        service.reopen(&ids(&[2])).unwrap();
        assert_eq!(service.undo().unwrap().as_deref(), Some("reopen 2"));
        assert!(is_done(&mut service, 1) && is_done(&mut service, 2));
    }

    #[test]
    fn forced_subtasks_name_their_parent() {
        let (_tmp, mut service) = service();
        add(&mut service, "First");
        add_under(&mut service, "a", 1).unwrap();
        add_under(&mut service, "b", 1).unwrap();
        add(&mut service, "Second");
        add_under(&mut service, "c", 4).unwrap();
        let report = service.complete(&ids(&[4, 1]), true).unwrap();
        assert_eq!(report.subtasks_completed, pairs(&[(4, 5), (1, 2), (1, 3)]));
    }
}
