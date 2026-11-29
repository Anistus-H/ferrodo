//! The task service: the one place where tasks are created and changed.
//!
//! The CLI and the TUI call only this module. Each call is one user-level
//! operation: it takes one [`Moment`](crate::clock::Moment) from the clock,
//! checks every rule, and then changes the database in one transaction that
//! is one undo group.

use jiff::Timestamp;

use crate::clock::{Clock, Moment};
use crate::error::Result;
use crate::model::{
    Project, ProjectId, ProjectName, ProjectRef, Recurrence, Schedule, ShortId, Status, Tag, TagId,
    TagName, Task, TaskId,
};
use crate::parse::{TaskDraft, parse_quick_add};
use crate::store::{Operation, Store, Writer};

/// Settings that change how the service behaves (from the config file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// How many operations `undo` can go back.
    pub undo_depth: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { undo_depth: 100 }
    }
}

/// What `add` takes besides the quick-add text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddOptions {
    /// The task's notes. Empty or whitespace-only notes are stored as none.
    pub notes: Option<String>,
    /// Make the new task a subtask of this task.
    pub parent: Option<ShortId>,
}

/// The task service. See the module docs.
#[derive(Debug)]
pub struct TaskService {
    store: Store,
    clock: Box<dyn Clock>,
    settings: Settings,
}

impl TaskService {
    /// A service over an open store.
    #[must_use]
    pub fn new(store: Store, clock: Box<dyn Clock>, settings: Settings) -> Self {
        Self {
            store,
            clock,
            settings,
        }
    }

    /// Adds a task from quick-add text (`Fix bug @work +backend p:h due:fri`).
    /// Its project and tags are created if they don't exist yet; a project
    /// name matches an existing project whatever its case.
    ///
    /// # Errors
    ///
    /// The quick-add errors ([`Error::InvalidToken`], [`Error::EmptyTitle`],
    /// …), and database errors. Nothing is saved when it fails.
    pub fn add(&mut self, input: &str, options: AddOptions) -> Result<Task> {
        let moment = self.clock.moment();
        let draft = parse_quick_add(input, moment.today)?;
        let notes = options.notes.filter(|notes| !notes.trim().is_empty());
        let op = self.operation("add", moment);
        self.store.write(&op, |w| {
            let project = draft
                .project
                .as_ref()
                .map(|name| project_ref(w, name, moment.now))
                .transpose()?;
            for tag in &draft.tags {
                ensure_tag(w, tag, moment.now)?;
            }
            let short_id = w.next_short_id()?;
            let task = new_task(draft, short_id, notes, project, moment.now);
            w.insert_task(&task)?;
            w.set_description(format!("add {}", short_id.get()));
            Ok(task)
        })
    }

    /// Undoes the last operation, made here or by another `fdo`. Returns its
    /// description (`"add 12"`), or `None` if there is nothing to undo.
    ///
    /// # Errors
    ///
    /// Database errors, including [`Error::DatabaseBusy`].
    pub fn undo(&mut self) -> Result<Option<String>> {
        let moment = self.clock.moment();
        self.store.undo(moment.now)
    }

    fn operation(&self, description: &str, moment: Moment) -> Operation {
        Operation {
            description: description.to_string(),
            now: moment.now,
            undo_depth: self.settings.undo_depth,
        }
    }
}

/// The live project with this name (any case), created if there is none.
fn project_ref(w: &mut Writer<'_>, name: &ProjectName, now: Timestamp) -> Result<ProjectRef> {
    if let Some(project) = w.reader().project_by_name(name)? {
        return Ok(ProjectRef {
            id: project.id,
            name: project.name,
        });
    }
    let project = Project {
        id: ProjectId::generate(now),
        name: name.clone(),
        created_at: now,
        updated_at: now,
        deleted_at: None,
    };
    w.insert_project(&project)?;
    Ok(ProjectRef {
        id: project.id,
        name: project.name,
    })
}

/// Creates the tag if there is no live tag with this name.
fn ensure_tag(w: &mut Writer<'_>, name: &TagName, now: Timestamp) -> Result<()> {
    if w.reader().tag_by_name(name)?.is_none() {
        w.insert_tag(&Tag {
            id: TagId::generate(now),
            name: name.clone(),
            created_at: now,
            updated_at: now,
            deleted_at: None,
        })?;
    }
    Ok(())
}

/// A new open task from a draft. A recurring task's anchor is its due date.
fn new_task(
    draft: TaskDraft,
    short_id: ShortId,
    notes: Option<String>,
    project: Option<ProjectRef>,
    now: Timestamp,
) -> Task {
    let schedule = match (draft.due, draft.every) {
        (None, _) => Schedule::Unscheduled,
        (Some(due), None) => Schedule::Due(due),
        (Some(due), Some(rule)) => Schedule::Recurring {
            due,
            recurrence: Recurrence { rule, anchor: due },
        },
    };
    Task {
        id: TaskId::generate(now),
        short_id,
        title: draft.title,
        notes,
        status: Status::Open,
        priority: draft.priority,
        schedule,
        project,
        tags: draft.tags,
        parent: None,
        created_at: now,
        updated_at: now,
        deleted_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::clock::FixedClock;
    use crate::model::{Priority, ProjectName, Schedule, ShortId, TagName};
    use crate::parse::parse_rule;
    use crate::store::Store;
    use jiff::Timestamp;
    use jiff::civil::Date;
    use jiff::tz::TimeZone;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// Friday 2026-10-09, 10:00 UTC.
    fn now() -> Timestamp {
        ts("2026-10-09T10:00:00.123Z")
    }

    fn service() -> (tempfile::TempDir, TaskService) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        let clock = Box::new(FixedClock::new(now(), TimeZone::UTC));
        (tmp, TaskService::new(store, clock, Settings::default()))
    }

    fn add(service: &mut TaskService, input: &str) -> Task {
        service.add(input, AddOptions::default()).unwrap()
    }

    fn project_named(service: &mut TaskService, name: &str) -> Option<crate::model::Project> {
        let name = ProjectName::new(name).unwrap();
        service.store.read(|r| r.project_by_name(&name)).unwrap()
    }

    fn tag_named(service: &mut TaskService, name: &str) -> Option<crate::model::Tag> {
        let name = TagName::new(name).unwrap();
        service.store.read(|r| r.tag_by_name(&name)).unwrap()
    }

    fn by_short_id(service: &mut TaskService, id: u64) -> Option<Task> {
        let id = ShortId::new(id).unwrap();
        service.store.read(|r| r.task_by_short_id(id)).unwrap()
    }

    #[test]
    fn add_returns_the_saved_task() {
        let (_tmp, mut service) = service();
        let task = add(&mut service, "Fix bug @work +be p:h due:fri");
        assert_eq!(task.short_id.get(), 1);
        assert_eq!(task.title.as_str(), "Fix bug");
        assert_eq!(task.project.as_ref().unwrap().name.as_str(), "work");
        assert_eq!(task.tags, [TagName::new("be").unwrap()].into());
        assert_eq!(task.priority, Some(Priority::High));
        assert_eq!(task.schedule, Schedule::Due(d("2026-10-16")));
        assert_eq!((task.created_at, task.updated_at), (now(), now()));
        assert_eq!(by_short_id(&mut service, 1), Some(task));
    }

    #[test]
    fn short_ids_count_up() {
        let (_tmp, mut service) = service();
        let ids: Vec<u64> = ["a", "b", "c"]
            .iter()
            .map(|t| add(&mut service, t).short_id.get())
            .collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    /// The spec's test: an undone add's short ID is never handed out again.
    #[test]
    fn undo_never_reuses_a_short_id() {
        let (_tmp, mut service) = service();
        for n in 1..=11 {
            add(&mut service, &format!("task {n}"));
        }
        assert_eq!(add(&mut service, "twelve").short_id.get(), 12);
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 12"));
        assert_eq!(by_short_id(&mut service, 12), None);
        assert_eq!(add(&mut service, "thirteen").short_id.get(), 13);
    }

    #[test]
    fn undo_with_nothing_to_undo() {
        let (_tmp, mut service) = service();
        assert_eq!(service.undo().unwrap(), None);
    }

    #[test]
    fn projects_are_reused_whatever_the_case() {
        let (_tmp, mut service) = service();
        let a = add(&mut service, "a @work");
        let b = add(&mut service, "b @WORK");
        let (pa, pb) = (a.project.unwrap(), b.project.unwrap());
        assert_eq!(pa.id, pb.id);
        assert_eq!(pb.name.as_str(), "work");
        assert_eq!(project_named(&mut service, "Work").unwrap().id, pa.id);
    }

    #[test]
    fn tags_are_reused_or_created() {
        let (_tmp, mut service) = service();
        add(&mut service, "a +x");
        let x = tag_named(&mut service, "x").unwrap();
        let b = add(&mut service, "b +x +y");
        assert_eq!(tag_named(&mut service, "x").unwrap().id, x.id);
        assert!(tag_named(&mut service, "y").is_some());
        assert_eq!(b.tags.len(), 2);
    }

    #[test]
    fn undo_removes_only_what_the_add_created() {
        let (_tmp, mut service) = service();
        let a = add(&mut service, "a +x");
        add(&mut service, "b @home +x +y");
        assert_eq!(service.undo().unwrap().as_deref(), Some("add 2"));
        assert_eq!(project_named(&mut service, "home"), None);
        assert_eq!(tag_named(&mut service, "y"), None);
        assert!(tag_named(&mut service, "x").is_some());
        assert_eq!(by_short_id(&mut service, 1), Some(a));
    }

    #[test]
    fn empty_notes_are_no_notes() {
        let (_tmp, mut service) = service();
        for notes in ["", "  \n "] {
            let options = AddOptions {
                notes: Some(notes.to_string()),
                ..AddOptions::default()
            };
            assert_eq!(service.add("x", options).unwrap().notes, None, "{notes:?}");
        }
        let options = AddOptions {
            notes: Some(" keep  me\n".to_string()),
            ..AddOptions::default()
        };
        assert_eq!(
            service.add("x", options).unwrap().notes.as_deref(),
            Some(" keep  me\n")
        );
    }

    #[test]
    fn a_recurring_task_is_anchored_on_its_due_date() {
        let (_tmp, mut service) = service();
        let task = add(&mut service, "Standup every:week");
        let Schedule::Recurring { due, recurrence } = task.schedule else {
            panic!("{:?}", task.schedule);
        };
        assert_eq!(due, d("2026-10-09"));
        assert_eq!(recurrence.rule, parse_rule("1w").unwrap());
        assert_eq!(recurrence.anchor, due);
    }

    #[test]
    fn bad_input_writes_nothing() {
        let (_tmp, mut service) = service();
        assert!(service.add("x due:frday", AddOptions::default()).is_err());
        assert!(matches!(
            service.add("@work +a", AddOptions::default()),
            Err(Error::EmptyTitle)
        ));
        assert_eq!(add(&mut service, "ok").short_id.get(), 1);
        assert_eq!(project_named(&mut service, "work"), None);
        assert_eq!(tag_named(&mut service, "a"), None);
    }
}
