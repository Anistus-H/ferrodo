//! Deleting tasks: soft delete, with a parent's subtasks only on `force`.

use std::collections::HashSet;

use jiff::Timestamp;

use super::TaskService;
use super::complete::{joined, load};
use crate::error::{Error, Result};
use crate::model::{ShortId, Task, TaskId};
use crate::store::Writer;

/// What [`TaskService::delete`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteReport {
    /// The requested tasks, now deleted, in the order asked for.
    pub deleted: Vec<ShortId>,
    /// Subtasks deleted along with their parent (`force`), as
    /// `(parent, subtask)`: parents in request order, subtasks oldest first.
    pub subtasks_deleted: Vec<(ShortId, ShortId)>,
}

impl TaskService {
    /// Deletes tasks (soft delete), all in one undoable step.
    ///
    /// A parent with live subtasks (open or done) that are not in `ids` is
    /// refused unless `force` is set, which deletes those subtasks too.
    /// Deleting a subtask never completes or changes its parent.
    ///
    /// # Errors
    ///
    /// [`Error::TaskNotFound`] for an ID with no live task,
    /// [`Error::Refused`] for a parent with subtasks without `force`, and
    /// database errors. Nothing changes when it fails.
    pub fn delete(&mut self, ids: &[ShortId], force: bool) -> Result<DeleteReport> {
        let moment = self.clock.moment();
        let op = self.operation("delete", moment);
        self.store.write(&op, |w| {
            let tasks = load(w, ids)?;

            // Check every parent before changing anything.
            let requested: HashSet<TaskId> = tasks.iter().map(|task| task.id).collect();
            let mut extra = Vec::new();
            for task in &tasks {
                let blocking: Vec<Task> = w
                    .reader()
                    .subtasks(task.id)?
                    .into_iter()
                    .filter(|sub| !requested.contains(&sub.id))
                    .collect();
                if blocking.is_empty() {
                    continue;
                }
                if !force {
                    let n = blocking.len();
                    let noun = if n == 1 { "subtask" } else { "subtasks" };
                    return Err(Error::Refused {
                        reason: format!("task {} has {n} {noun}", task.short_id.get()),
                        hint: "use --force to delete them too",
                    });
                }
                extra.extend(blocking.into_iter().map(|sub| (task.short_id, sub)));
            }

            let mut report = DeleteReport::default();
            for task in tasks {
                report.deleted.push(task.short_id);
                mark_deleted(w, task, moment.now)?;
            }
            for (parent, sub) in extra {
                report.subtasks_deleted.push((parent, sub.short_id));
                mark_deleted(w, sub, moment.now)?;
            }
            w.set_description(format!("delete {}", joined(&report.deleted)));
            Ok(report)
        })
    }
}

fn mark_deleted(w: &mut Writer<'_>, mut task: Task, now: Timestamp) -> Result<()> {
    task.deleted_at = Some(now);
    task.updated_at = now;
    w.update_task(&task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::Settings;
    use crate::service::test_support::*;

    fn ids(list: &[u64]) -> Vec<ShortId> {
        list.iter().map(|&n| ShortId::new(n).unwrap()).collect()
    }

    fn pairs(list: &[(u64, u64)]) -> Vec<(ShortId, ShortId)> {
        list.iter()
            .map(|&(a, b)| (ShortId::new(a).unwrap(), ShortId::new(b).unwrap()))
            .collect()
    }

    fn is_live(service: &mut TaskService, id: u64) -> bool {
        by_short_id(service, id).is_some()
    }

    /// Task 1 with subtasks 2 (open) and 3 (done).
    fn family(service: &mut TaskService) {
        add(service, "Parent");
        add_under(service, "first", 1).unwrap();
        add_under(service, "second", 1).unwrap();
        service.complete(&ids(&[3]), false).unwrap();
    }

    #[test]
    fn deletes_tasks() {
        let (_tmp, mut service) = service();
        let a = add(&mut service, "a");
        add(&mut service, "b");
        let report = service.delete(&ids(&[2, 1]), false).unwrap();
        assert_eq!(report.deleted, ids(&[2, 1]));
        assert!(!is_live(&mut service, 1) && !is_live(&mut service, 2));
        let a = service.store.read(|r| r.task(a.id)).unwrap().unwrap();
        assert_eq!((a.deleted_at, a.updated_at), (Some(now()), now()));
    }

    #[test]
    fn an_unknown_id_changes_nothing() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        let err = service.delete(&ids(&[1, 99]), false).unwrap_err();
        assert!(matches!(err, Error::TaskNotFound { id: 99 }), "{err:?}");
        assert!(is_live(&mut service, 1));
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 1"));
    }

    #[test]
    fn a_deleted_task_is_not_found() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        service.delete(&ids(&[1]), false).unwrap();
        let err = service.delete(&ids(&[1]), false).unwrap_err();
        assert!(matches!(err, Error::TaskNotFound { id: 1 }), "{err:?}");
    }

    #[test]
    fn repeated_ids_count_once() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        let report = service.delete(&ids(&[1, 1]), false).unwrap();
        assert_eq!(report.deleted, ids(&[1]));
        assert_eq!(service.undo().unwrap().as_deref(), Some("delete 1"));
    }

    #[test]
    fn a_parent_with_subtasks_needs_force() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let err = service.delete(&ids(&[1]), false).unwrap_err();
        assert_eq!(err.to_string(), "task 1 has 2 subtasks");
        assert_eq!(err.hint(), Some("use --force to delete them too"));
        assert_eq!(err.exit_code(), 4);
        assert!((1..=3).all(|id| is_live(&mut service, id)));

        let report = service.delete(&ids(&[1]), true).unwrap();
        assert_eq!(report.deleted, ids(&[1]));
        assert_eq!(report.subtasks_deleted, pairs(&[(1, 2), (1, 3)]));
        assert!((1..=3).all(|id| !is_live(&mut service, id)));
    }

    #[test]
    fn one_subtask_is_singular() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent");
        add_under(&mut service, "only", 1).unwrap();
        let err = service.delete(&ids(&[1]), false).unwrap_err();
        assert_eq!(err.to_string(), "task 1 has 1 subtask");
    }

    #[test]
    fn listed_subtasks_do_not_block_their_parent() {
        let (_tmp, mut service) = service();
        family(&mut service);
        let report = service.delete(&ids(&[2, 3, 1]), false).unwrap();
        assert_eq!(report.deleted, ids(&[2, 3, 1]));
        assert_eq!(report.subtasks_deleted, pairs(&[]));
    }

    #[test]
    fn the_first_blocked_parent_in_request_order_is_named() {
        let (_tmp, mut service) = service();
        family(&mut service); // 1 with 2, 3
        add(&mut service, "Other"); // 4
        add_under(&mut service, "fifth", 4).unwrap(); // 5
        let err = service.delete(&ids(&[2, 4, 1]), false).unwrap_err();
        assert_eq!(err.to_string(), "task 4 has 1 subtask");
        assert!((1..=5).all(|id| is_live(&mut service, id)));
    }

    #[test]
    fn deleted_subtasks_do_not_block() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.delete(&ids(&[3]), false).unwrap();
        service.delete(&ids(&[2]), false).unwrap();
        assert_eq!(
            service.delete(&ids(&[1]), false).unwrap().deleted,
            ids(&[1])
        );
    }

    #[test]
    fn deleting_the_last_open_subtask_leaves_the_parent_open() {
        let settings = Settings {
            auto_complete_parent: true,
            ..Settings::default()
        };
        let (_tmp, mut service) = service_with(settings);
        family(&mut service);
        service.delete(&ids(&[2]), false).unwrap();
        let parent = by_short_id(&mut service, 1).unwrap();
        assert!(!parent.status.is_done());
        assert_eq!(parent.updated_at, now()); // as added: untouched
    }

    #[test]
    fn undo_restores_a_forced_delete() {
        let (_tmp, mut service) = service();
        family(&mut service);
        service.delete(&ids(&[1]), true).unwrap();
        assert_eq!(service.undo().unwrap().as_deref(), Some("delete 1"));
        assert!((1..=3).all(|id| is_live(&mut service, id)));
        assert!(by_short_id(&mut service, 3).unwrap().status.is_done());
    }

    #[test]
    fn forced_subtasks_name_their_parent() {
        let (_tmp, mut service) = service();
        add(&mut service, "First");
        add_under(&mut service, "a", 1).unwrap();
        add_under(&mut service, "b", 1).unwrap();
        add(&mut service, "Second");
        add_under(&mut service, "c", 4).unwrap();
        let report = service.delete(&ids(&[4, 1]), true).unwrap();
        assert_eq!(report.subtasks_deleted, pairs(&[(4, 5), (1, 2), (1, 3)]));
    }
}
