//! The task service: the one place where tasks are created and changed.
//!
//! The CLI and the TUI call only this module. Each call is one user-level
//! operation: it takes one [`Moment`] from the clock,
//! checks every rule, and then changes the database in one transaction that
//! is one undo group.

use jiff::Timestamp;

use crate::clock::{Clock, Moment};
use crate::error::{Error, Result};
use crate::model::{
    Project, ProjectId, ProjectName, ProjectRef, Recurrence, Schedule, ShortId, Status, Tag, TagId,
    TagName, Task, TaskId,
};
use crate::parse::{Change, TaskDraft, parse_quick_add};
use crate::store::{Operation, Store, Writer};

mod complete;
mod delete;
mod edit;
mod export;
mod import;
mod rename;
mod views;

pub use complete::{CompleteReport, NextInstance, ReopenReport};
pub use delete::DeleteReport;
pub use edit::{EditOptions, EditReport};
pub use import::{ImportMode, ImportReport};
pub use rename::{RenameOutcome, RenameReport};
pub use views::{Overview, TaskDetail, View, ViewRow, matched_count};

/// Settings that change how the service behaves (from the config file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// How many operations `undo` can go back.
    pub undo_depth: usize,
    /// Complete a parent when its last open subtask is completed.
    pub auto_complete_parent: bool,
    /// Show done subtasks under an open parent in the views.
    pub show_done_subtasks: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            undo_depth: 100,
            auto_complete_parent: false,
            show_done_subtasks: true,
        }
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
            // Every rule is checked before anything is written.
            let parent = match options.parent {
                Some(id) => {
                    let parent = check_parent(w, id)?;
                    if draft.every.is_some() {
                        return Err(not_allowed(
                            "subtasks cannot recur".to_string(),
                            "leave out every:",
                        ));
                    }
                    let project = draft.project.clone().map_or(Change::Keep, Change::Set);
                    check_parent_project(&parent, &project)?;
                    Some(parent)
                }
                None => None,
            };
            let project = match &parent {
                Some(parent) => parent.project.clone(),
                None => draft
                    .project
                    .as_ref()
                    .map(|name| project_ref(w, name, moment.now))
                    .transpose()?,
            };
            for tag in &draft.tags {
                ensure_tag(w, tag, moment.now)?;
            }
            let short_id = w.next_short_id()?;
            let mut task = new_task(draft, short_id, notes, project, moment.now);
            task.parent = parent.map(|parent| parent.id);
            w.insert_task(&task)?;
            w.set_description(format!("add {}", short_id.get()));
            Ok(task)
        })
    }

    /// Today's date by the service's clock, so listings can say "today" and
    /// "overdue" by the same day the service uses.
    #[must_use]
    pub fn today(&self) -> jiff::civil::Date {
        self.clock.today()
    }

    /// Changes when another process commits to the database (see
    /// [`Store::data_version`]).
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn data_version(&mut self) -> Result<i64> {
        self.store.data_version()
    }

    /// Uses `settings` from now on (the TUI after the config changes).
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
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

/// A task that can take a subtask: live, open and top-level (I1, I4).
fn check_parent(w: &Writer<'_>, id: ShortId) -> Result<Task> {
    let parent = w
        .reader()
        .task_by_short_id(id)?
        .ok_or(Error::TaskNotFound { id: id.get() })?;
    if parent.parent.is_some() {
        return Err(not_allowed(
            format!("task {} is a subtask", id.get()),
            "subtasks cannot have subtasks; use its parent",
        ));
    }
    if parent.status.is_done() {
        return Err(not_allowed(
            format!("parent {} is done", id.get()),
            "reopen it first",
        ));
    }
    Ok(parent)
}

/// A subtask is always in its parent's project (I3): an `@project` given
/// with a parent must name that project (`@none`: the parent has none).
fn check_parent_project(parent: &Task, project: &Change<ProjectName>) -> Result<()> {
    let theirs = parent.project.as_ref().map(|p| p.name.as_str());
    let same = match project {
        Change::Keep => true,
        Change::Set(name) => theirs.is_some_and(|p| p.eq_ignore_ascii_case(name.as_str())),
        Change::Clear => theirs.is_none(),
    };
    if same {
        return Ok(());
    }
    Err(not_allowed(
        format!(
            "a subtask is always in its parent's project ({})",
            theirs.unwrap_or("no project")
        ),
        "leave out the @project",
    ))
}

fn not_allowed(reason: String, hint: &'static str) -> Error {
    Error::NotAllowed {
        reason,
        hint: Some(hint),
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

/// Fixtures shared by the service's test modules.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::clock::FixedClock;
    use crate::store::Store;
    use jiff::civil::Date;
    use jiff::tz::TimeZone;

    pub(crate) fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    pub(crate) fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// Friday 2026-10-09, 10:00 UTC.
    pub(crate) fn now() -> Timestamp {
        ts("2026-10-09T10:00:00.123Z")
    }

    pub(crate) fn service() -> (tempfile::TempDir, TaskService) {
        service_with(Settings::default())
    }

    pub(crate) fn add(service: &mut TaskService, input: &str) -> Task {
        service.add(input, AddOptions::default()).unwrap()
    }

    pub(crate) fn by_short_id(service: &mut TaskService, id: u64) -> Option<Task> {
        let id = ShortId::new(id).unwrap();
        service.store.read(|r| r.task_by_short_id(id)).unwrap()
    }

    pub(crate) fn add_under(service: &mut TaskService, input: &str, parent: u64) -> Result<Task> {
        let options = AddOptions {
            parent: Some(ShortId::new(parent).unwrap()),
            ..AddOptions::default()
        };
        service.add(input, options)
    }

    /// Saves a changed task directly, as a later operation would.
    pub(crate) fn save(service: &mut TaskService, task: &Task) {
        let op = service.operation("test", service.clock.moment());
        service.store.write(&op, |w| w.update_task(task)).unwrap();
    }

    pub(crate) fn project_named(service: &mut TaskService, name: &str) -> Option<Project> {
        let name = ProjectName::new(name).unwrap();
        service.store.read(|r| r.project_by_name(&name)).unwrap()
    }

    pub(crate) fn tag_named(service: &mut TaskService, name: &str) -> Option<Tag> {
        let name = TagName::new(name).unwrap();
        service.store.read(|r| r.tag_by_name(&name)).unwrap()
    }

    /// Seeds the spec's 10,000 live tasks (§15.4) plus 500 deleted ones:
    /// 10 projects, 20 tags, every priority, due dates around today, done
    /// tasks and subtasks.
    pub(crate) fn seed_10k(s: &mut TaskService) -> (ProjectName, TagName) {
        use crate::model::{Priority, Schedule, TaskId, Title};
        use crate::service::{ensure_tag, project_ref};
        use jiff::{SignedDuration, ToSpan};

        let today = d("2026-10-09");
        let op = s.operation("seed", s.clock.moment());
        s.store
            .write(&op, |w| {
                let mut projects = Vec::new();
                for p in 0..10 {
                    let name = ProjectName::new(&format!("project{p}")).unwrap();
                    projects.push(project_ref(w, &name, now())?);
                }
                let tags: Vec<TagName> = (0..20)
                    .map(|t| TagName::new(&format!("tag{t}")).unwrap())
                    .collect();
                for name in &tags {
                    ensure_tag(w, name, now())?;
                }
                let mut tops: Vec<Task> = Vec::new();
                for i in 0..10_500_u64 {
                    let created = now()
                        .checked_sub(SignedDuration::from_secs(20_000 - i.cast_signed()))
                        .unwrap();
                    let due = (i % 5 != 0).then(|| {
                        let offset = (i * 37 % 91).cast_signed() - 30;
                        today.checked_add(offset.days()).unwrap()
                    });
                    let mut task = Task {
                        id: TaskId::from_parts(created, u128::from(i)),
                        short_id: w.next_short_id()?,
                        title: Title::new(&format!("task {i}")).unwrap(),
                        notes: (i % 10 == 0).then(|| format!("notes for task {i}")),
                        status: Status::Open,
                        priority: [
                            None,
                            Some(Priority::Low),
                            Some(Priority::Med),
                            Some(Priority::High),
                        ][usize::try_from(i / 3 % 4).unwrap()],
                        schedule: due.map_or(Schedule::Unscheduled, Schedule::Due),
                        project: (i % 3 != 0)
                            .then(|| projects[usize::try_from(i / 7 % 10).unwrap()].clone()),
                        tags: (0..i % 4)
                            .map(|k| tags[usize::try_from((i * 7 + k * 3) % 20).unwrap()].clone())
                            .collect(),
                        parent: None,
                        created_at: created,
                        updated_at: created,
                        deleted_at: (i >= 10_000).then_some(created),
                    };
                    let parent = (i % 5 == 1 && i < 10_000 && !tops.is_empty())
                        .then(|| &tops[usize::try_from(i * 13).unwrap() % tops.len()]);
                    let done = i % 4 == 0 || parent.is_some_and(|p| p.status.is_done());
                    if done {
                        task.status = Status::Done {
                            completed_at: created,
                        };
                    }
                    if let Some(parent) = parent {
                        task.parent = Some(parent.id);
                        task.project.clone_from(&parent.project);
                    }
                    w.insert_task(&task)?;
                    if task.parent.is_none() && task.deleted_at.is_none() {
                        tops.push(task);
                    }
                }
                Ok(())
            })
            .unwrap();
        (
            ProjectName::new("project1").unwrap(),
            TagName::new("tag1").unwrap(),
        )
    }

    /// A service with these settings (the default one is `service()`).
    pub(crate) fn service_with(settings: Settings) -> (tempfile::TempDir, TaskService) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
        let clock = Box::new(FixedClock::new(now(), TimeZone::UTC));
        (tmp, TaskService::new(store, clock, settings))
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::model::{Priority, Schedule, TagName};
    use crate::parse::parse_rule;

    #[test]
    fn show_returns_the_family() {
        let (_tmp, mut service) = service();
        let parent = add(&mut service, "Parent");
        let first = add_under(&mut service, "first", 1).unwrap();
        add_under(&mut service, "gone", 1).unwrap();
        service.delete(&[ShortId::new(3).unwrap()], false).unwrap();
        let one = |n| ShortId::new(n).unwrap();
        let child = service.show(one(2)).unwrap();
        assert_eq!(child.task, first);
        assert_eq!(child.parent, Some(parent.clone()));
        assert_eq!(child.subtasks, vec![]);
        let top = service.show(one(1)).unwrap();
        assert_eq!((top.task, top.parent), (parent, None));
        assert_eq!(top.subtasks, vec![first]);
    }

    #[test]
    fn show_unknown_or_deleted() {
        let (_tmp, mut service) = service();
        add(&mut service, "a");
        service.delete(&[ShortId::new(1).unwrap()], false).unwrap();
        for id in [1, 99] {
            let err = service.show(ShortId::new(id).unwrap()).unwrap_err();
            assert!(
                matches!(err, Error::TaskNotFound { id: n } if n == id),
                "{err:?}"
            );
        }
    }

    #[test]
    fn today_is_the_clock_s() {
        let (_tmp, service) = service();
        assert_eq!(service.today(), d("2026-10-09"));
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

    // ---- subtasks --------------------------------------------------------

    fn assert_not_allowed(result: Result<Task>, reason: &str, hint: &str) {
        match result {
            Err(Error::NotAllowed {
                reason: got,
                hint: got_hint,
            }) => {
                assert_eq!((got.as_str(), got_hint), (reason, Some(hint)));
            }
            other => panic!("expected NotAllowed, got {other:?}"),
        }
    }

    #[test]
    fn a_subtask_takes_its_parents_project() {
        let (_tmp, mut service) = service();
        let parent = add(&mut service, "Parent @work");
        let child = add_under(&mut service, "child", 1).unwrap();
        assert_eq!(child.project, parent.project);
        assert_eq!(child.parent, Some(parent.id));
        let same = add_under(&mut service, "child @WORK", 1).unwrap();
        assert_eq!(same.project, parent.project);
    }

    #[test]
    fn a_subtask_cannot_name_another_project() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent @work");
        assert_not_allowed(
            add_under(&mut service, "child @home", 1),
            "a subtask is always in its parent's project (work)",
            "leave out the @project",
        );
        add(&mut service, "Loose parent");
        assert_not_allowed(
            add_under(&mut service, "child @home", 2),
            "a subtask is always in its parent's project (no project)",
            "leave out the @project",
        );
        assert_eq!(project_named(&mut service, "home"), None);
    }

    #[test]
    fn the_parent_must_exist_and_be_live() {
        let (_tmp, mut service) = service();
        assert!(matches!(
            add_under(&mut service, "child", 99),
            Err(Error::TaskNotFound { id: 99 })
        ));
        let mut parent = add(&mut service, "Parent");
        parent.deleted_at = Some(now());
        save(&mut service, &parent);
        assert!(matches!(
            add_under(&mut service, "child", 1),
            Err(Error::TaskNotFound { id: 1 })
        ));
    }

    #[test]
    fn the_parent_must_be_open() {
        let (_tmp, mut service) = service();
        let mut parent = add(&mut service, "Parent");
        parent.status = Status::Done {
            completed_at: now(),
        };
        save(&mut service, &parent);
        assert_not_allowed(
            add_under(&mut service, "child", 1),
            "parent 1 is done",
            "reopen it first",
        );
    }

    #[test]
    fn subtasks_cannot_have_subtasks() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent");
        add_under(&mut service, "child", 1).unwrap();
        assert_not_allowed(
            add_under(&mut service, "grandchild", 2),
            "task 2 is a subtask",
            "subtasks cannot have subtasks; use its parent",
        );
    }

    #[test]
    fn subtasks_cannot_recur() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent");
        assert_not_allowed(
            add_under(&mut service, "x every:week", 1),
            "subtasks cannot recur",
            "leave out every:",
        );
    }

    #[test]
    fn a_refused_subtask_uses_no_short_id() {
        let (_tmp, mut service) = service();
        add(&mut service, "Parent @work");
        assert!(add_under(&mut service, "child @home +new", 1).is_err());
        assert!(add_under(&mut service, "child", 42).is_err());
        assert_eq!(add(&mut service, "next").short_id.get(), 2);
        assert_eq!(tag_named(&mut service, "new"), None);
    }
}
