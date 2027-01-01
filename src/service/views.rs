//! Smart views (Today, Upcoming, Inbox, All, Done, a project, a tag): which
//! tasks they show, nested how, in what order.
//!
//! Every live task is loaded once and matched in memory: filters must be,
//! since their text matching folds Unicode case, which SQLite can't.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use jiff::Timestamp;
use jiff::civil::Date;

use super::TaskService;
use crate::error::Result;
use crate::model::{Priority, ProjectId, ProjectName, ProjectRef, ShortId, TagName, Task, TaskId};
use crate::parse::{Filter, StatusMatch, parse_filter};

/// A smart view (spec §8.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// Open tasks due today or earlier.
    Today,
    /// Open tasks due after today.
    Upcoming,
    /// Open top-level tasks with no project.
    Inbox,
    /// Every open task.
    All,
    /// Done tasks, most recently completed first.
    Done,
    /// Open tasks in this project (any case).
    Project(ProjectName),
    /// Open tasks with this tag.
    Tag(TagName),
}

/// One top-level row of a view, with the subtasks shown under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewRow {
    /// A top-level task (or a subtask whose parent is not live).
    pub task: Task,
    /// The task does not match the view itself; it is shown (dimmed) only
    /// because some of its subtasks do.
    pub context: bool,
    /// The subtasks shown under it, oldest first.
    pub subtasks: Vec<Task>,
    /// Per shown subtask, whether it matches the view and filter itself;
    /// the others are shown only with their parent (open subtasks, or done
    /// ones with `ui.show_done_subtasks`).
    pub subtask_matched: Vec<bool>,
    /// `(done, total)` over all of the task's live subtasks, shown or not,
    /// for progress like `(1/3)`.
    pub subtask_counts: (usize, usize),
}

/// The counts a view list needs, from one load of the tasks: how many
/// tasks each smart view, project and tag holds (see [`matched_count`]).
/// Unlike [`TaskService::projects`], which counts rows, a project with a
/// parent and two open subtasks counts 3 here.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Overview {
    /// Tasks in Today.
    pub today: usize,
    /// Tasks in Upcoming.
    pub upcoming: usize,
    /// Tasks in the Inbox.
    pub inbox: usize,
    /// Tasks in All.
    pub all: usize,
    /// Projects with open tasks and their counts, sorted by name.
    pub projects: Vec<(ProjectRef, usize)>,
    /// Tags with open tasks and their counts, sorted by name.
    pub tags: Vec<(TagName, usize)>,
}

/// How many listed tasks match the view and filter: rows that aren't
/// context rows, and subtasks that match by themselves (not those shown
/// only with their parent).
#[must_use]
pub fn matched_count(rows: &[ViewRow]) -> usize {
    rows.iter()
        .map(|row| usize::from(!row.context) + row.subtask_matched.iter().filter(|m| **m).count())
        .sum()
}

/// One task with its family, for `fdo show`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDetail {
    /// The task.
    pub task: Task,
    /// Its parent, if it is a subtask.
    pub parent: Option<Task>,
    /// Its live subtasks, oldest first.
    pub subtasks: Vec<Task>,
}

impl TaskService {
    /// The rows of `view`, narrowed by `filter` (filter words, §8.2).
    ///
    /// A matching top-level task is a row with its matching and open
    /// subtasks under it, plus its done ones if `show_done_subtasks` is set.
    /// A subtask that matches while its parent doesn't brings the parent in
    /// as a context row holding only the matching subtasks. A filter's `is:`
    /// replaces only the view's status; its other conditions still apply.
    ///
    /// # Errors
    ///
    /// Filter parse errors ([`Error::InvalidToken`](crate::Error::InvalidToken),
    /// [`Error::MultipleTokens`](crate::Error::MultipleTokens)), and database
    /// errors.
    pub fn view(&mut self, view: &View, filter: &str) -> Result<Vec<ViewRow>> {
        self.view_with(view, filter, self.settings.show_done_subtasks)
    }

    /// [`view`](Self::view) with every done subtask listed, whatever the
    /// settings say (for output that must not depend on display settings,
    /// such as `--json`).
    ///
    /// # Errors
    ///
    /// As [`view`](Self::view).
    pub fn view_every_subtask(&mut self, view: &View, filter: &str) -> Result<Vec<ViewRow>> {
        self.view_with(view, filter, true)
    }

    fn view_with(
        &mut self,
        view: &View,
        filter: &str,
        show_done_subtasks: bool,
    ) -> Result<Vec<ViewRow>> {
        let (tasks, today) = self.live_tasks()?;
        let filter = parse_filter(filter, today)?;
        let layout = layout(&tasks, view, &filter, today, show_done_subtasks);
        // Move each task out by index; `layout` uses every index at most once.
        let mut tasks: Vec<Option<Task>> = tasks.into_iter().map(Some).collect();
        let mut rows = Vec::with_capacity(layout.len());
        for row in layout {
            let Some(task) = tasks[row.row].take() else {
                continue;
            };
            let (subtasks, subtask_matched) = row
                .subtasks
                .into_iter()
                .filter_map(|(k, matched)| tasks[k].take().map(|task| (task, matched)))
                .unzip();
            rows.push(ViewRow {
                task,
                context: row.context,
                subtasks,
                subtask_matched,
                subtask_counts: row.subtask_counts,
            });
        }
        Ok(rows)
    }

    /// The live task `id` with its live parent and live subtasks.
    ///
    /// # Errors
    ///
    /// [`Error::TaskNotFound`](crate::Error::TaskNotFound) if no live task
    /// has that ID, and database errors.
    pub fn show(&mut self, id: ShortId) -> Result<TaskDetail> {
        self.store.read(|r| {
            let task = r
                .task_by_short_id(id)?
                .ok_or(crate::Error::TaskNotFound { id: id.get() })?;
            let parent = match task.parent {
                Some(parent) => r.task(parent)?.filter(|p| !p.is_deleted()),
                None => None,
            };
            let subtasks = r.subtasks(task.id)?;
            Ok(TaskDetail {
                task,
                parent,
                subtasks,
            })
        })
    }

    /// Every project with open tasks (its ID and stored spelling), with the
    /// number of rows its view shows, sorted by name ignoring case.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn projects(&mut self) -> Result<Vec<(ProjectRef, usize)>> {
        let (tasks, _) = self.live_tasks()?;
        Ok(project_counts(&tasks))
    }

    /// Every tag with open tasks, with the number of rows its view shows,
    /// sorted by name.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn tags(&mut self) -> Result<Vec<(TagName, usize)>> {
        let (tasks, _) = self.live_tasks()?;
        Ok(tag_counts(&tasks))
    }

    /// The smart views' counts and the projects and tags with open tasks,
    /// from a single load of the tasks.
    ///
    /// # Errors
    ///
    /// Database errors.
    pub fn overview(&mut self) -> Result<Overview> {
        let (tasks, today) = self.live_tasks()?;
        Ok(Self::overview_of(&tasks, today))
    }

    /// The rows of each `(view, filter)` and the [`Overview`], from a single
    /// load of the tasks (a TUI reload).
    ///
    /// # Errors
    ///
    /// Filter parse errors, and database errors.
    pub fn views_with_overview(
        &mut self,
        requests: &[(View, &str)],
    ) -> Result<(Vec<Vec<ViewRow>>, Overview)> {
        let (tasks, today) = self.live_tasks()?;
        let show = self.settings.show_done_subtasks;
        let mut layouts = Vec::with_capacity(requests.len());
        for (view, filter) in requests {
            let filter = parse_filter(filter, today)?;
            layouts.push(layout(&tasks, view, &filter, today, show));
        }
        let overview = Self::overview_of(&tasks, today);
        // The last view takes its tasks out of the list (no copies); earlier
        // ones copy theirs, since a task can be in several views.
        let mut tasks: Vec<Option<Task>> = tasks.into_iter().map(Some).collect();
        let last = layouts.len().saturating_sub(1);
        let mut all = Vec::with_capacity(layouts.len());
        for (n, layout) in layouts.into_iter().enumerate() {
            let mut get = |k: usize| {
                if n == last {
                    tasks[k].take()
                } else {
                    tasks[k].clone()
                }
            };
            let mut rows = Vec::with_capacity(layout.len());
            for row in layout {
                let Some(task) = get(row.row) else {
                    continue;
                };
                let (subtasks, subtask_matched) = row
                    .subtasks
                    .into_iter()
                    .filter_map(|(k, matched)| get(k).map(|task| (task, matched)))
                    .unzip();
                rows.push(ViewRow {
                    task,
                    context: row.context,
                    subtasks,
                    subtask_matched,
                    subtask_counts: row.subtask_counts,
                });
            }
            all.push(rows);
        }
        Ok((all, overview))
    }

    fn overview_of(tasks: &[Task], today: Date) -> Overview {
        // A view's matched count is simply how many tasks match it: every
        // matching task is listed, as a row or under its parent.
        let none = Filter::default();
        let count = |view: View| {
            let status = view.default_status();
            tasks
                .iter()
                .filter(|t| view.holds(t, today) && none.matches(t, status))
                .count()
        };
        Overview {
            today: count(View::Today),
            upcoming: count(View::Upcoming),
            inbox: count(View::Inbox),
            all: count(View::All),
            projects: project_task_counts(tasks),
            tags: tag_task_counts(tasks),
        }
    }

    /// Every live task, and today's date.
    fn live_tasks(&mut self) -> Result<(Vec<Task>, Date)> {
        let today = self.clock.moment().today;
        // The method path doesn't satisfy `read`'s higher-ranked closure bound.
        #[allow(clippy::redundant_closure_for_method_calls)]
        let tasks = self.store.read(|r| r.live_tasks())?;
        Ok((tasks, today))
    }
}

impl View {
    /// The status shown when the filter has no `is:`.
    fn default_status(&self) -> StatusMatch {
        match self {
            Self::Done => StatusMatch::Done,
            _ => StatusMatch::Open,
        }
    }

    /// The view's own condition, besides the status.
    fn holds(&self, task: &Task, today: Date) -> bool {
        let due = task.schedule.due();
        match self {
            Self::Today => due.is_some_and(|d| d <= today),
            Self::Upcoming => due.is_some_and(|d| d > today),
            Self::Inbox => task.parent.is_none() && task.project.is_none(),
            Self::All | Self::Done => true,
            Self::Project(name) => task
                .project
                .as_ref()
                .is_some_and(|p| p.name.as_str().eq_ignore_ascii_case(name.as_str())),
            Self::Tag(name) => task.tags.contains(name),
        }
    }

    /// Where a task sorts in this view; smaller comes first.
    fn key(&self, task: &Task, today: Date) -> Key {
        let due = task.schedule.due();
        let completed = task.status.completed_at();
        let (lead, by_due, by_completed) = match self {
            Self::Today => (u8::from(due.is_none_or(|d| d >= today)), None, None),
            Self::Upcoming => (u8::from(due.is_none()), due, None),
            Self::Done => (u8::from(completed.is_none()), None, completed.map(Reverse)),
            _ => (0, None, None),
        };
        (
            lead,
            by_due,
            by_completed,
            Reverse(task.priority),
            due.is_none(),
            due,
            task.created_at,
            task.short_id.get(),
        )
    }
}

/// A sort key: the view's own order first (overdue, due date, completion
/// time), then the default sort — priority high to none, due date with none
/// last, oldest first, short ID.
type Key = (
    u8,
    Option<Date>,
    Option<Reverse<Timestamp>>,
    Reverse<Option<Priority>>,
    bool,
    Option<Date>,
    Timestamp,
    u64,
);

/// A view row as indices into the loaded tasks.
#[derive(Debug)]
pub(super) struct Layout {
    pub row: usize,
    pub context: bool,
    /// The shown subtasks, each with whether it matches by itself.
    pub subtasks: Vec<(usize, bool)>,
    pub subtask_counts: (usize, usize),
}

/// The top-level tasks (indices into `tasks`) and the subtasks under each.
///
/// A task is a subtask only under a live, top-level parent other than
/// itself. Anything else — a subtask whose parent is not live, or deeper
/// nesting from a hand-edited database (I1) — is a top-level task, so it is
/// shown rather than dropped.
fn families(tasks: &[Task]) -> (Vec<usize>, HashMap<usize, Vec<usize>>) {
    let index: HashMap<TaskId, usize> = tasks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let parent_of = |i: usize| tasks[i].parent.and_then(|p| index.get(&p).copied());
    let mut top = Vec::new();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..tasks.len() {
        match parent_of(i) {
            Some(p) if p != i && parent_of(p).is_none() => children.entry(p).or_default().push(i),
            _ => top.push(i),
        }
    }
    (top, children)
}

/// [`TaskService::projects`] over loaded tasks: rows per project.
fn project_counts(tasks: &[Task]) -> Vec<(ProjectRef, usize)> {
    let by_id = row_counts(tasks, |task, found| {
        found.extend(task.project.as_ref().map(|p| p.id));
    });
    merge_projects(tasks, by_id)
}

/// Open tasks per project, as the Project views' [`matched_count`].
fn project_task_counts(tasks: &[Task]) -> Vec<(ProjectRef, usize)> {
    let mut by_id: BTreeMap<ProjectId, usize> = BTreeMap::new();
    for task in tasks.iter().filter(|t| !t.status.is_done()) {
        if let Some(p) = &task.project {
            *by_id.entry(p.id).or_insert(0) += 1;
        }
    }
    merge_projects(tasks, by_id)
}

/// Per-project counts keyed by ID, as `(project, count)` sorted by name;
/// projects whose names differ only in case are merged.
fn merge_projects(tasks: &[Task], by_id: BTreeMap<ProjectId, usize>) -> Vec<(ProjectRef, usize)> {
    let names: HashMap<ProjectId, &ProjectName> = tasks
        .iter()
        .filter_map(|t| t.project.as_ref())
        .map(|p| (p.id, &p.name))
        .collect();
    // Names are unique ignoring case, as the Project view matches them;
    // merge any rows that still differ only in case.
    let mut merged: BTreeMap<String, (ProjectId, &ProjectName, usize)> = BTreeMap::new();
    for (id, count) in by_id {
        let name = names[&id];
        let entry = merged
            .entry(name.as_str().to_ascii_lowercase())
            .or_insert((id, name, 0));
        // Keep the ID of the spelling shown.
        if name < entry.1 {
            (entry.0, entry.1) = (id, name);
        }
        entry.2 += count;
    }
    merged
        .into_values()
        .map(|(id, name, count)| {
            let project = ProjectRef {
                id,
                name: name.clone(),
            };
            (project, count)
        })
        .collect()
}

/// Open tasks per tag, as the Tag views' [`matched_count`].
fn tag_task_counts(tasks: &[Task]) -> Vec<(TagName, usize)> {
    let mut counts: BTreeMap<&TagName, usize> = BTreeMap::new();
    for task in tasks.iter().filter(|t| !t.status.is_done()) {
        for tag in &task.tags {
            *counts.entry(tag).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .map(|(tag, n)| (tag.clone(), n))
        .collect()
}

/// [`TaskService::tags`] over loaded tasks: rows per tag.
fn tag_counts(tasks: &[Task]) -> Vec<(TagName, usize)> {
    row_counts(tasks, |task, found| found.extend(task.tags.iter()))
        .into_iter()
        .map(|(name, count)| (name.clone(), count))
        .collect()
}

/// How many rows a Project or Tag view (no filter) shows for each name, in
/// one pass: a top-level task is a row under a name when it, or one of its
/// subtasks, is open and has that name. `names` adds a task's names to the
/// list it is given.
fn row_counts<'t, K: Ord>(
    tasks: &'t [Task],
    mut names: impl FnMut(&'t Task, &mut Vec<K>),
) -> BTreeMap<K, usize> {
    let (top, mut children) = families(tasks);
    let mut counts = BTreeMap::new();
    let mut found = Vec::new();
    for i in top {
        let family = std::iter::once(i).chain(children.remove(&i).unwrap_or_default());
        for k in family {
            if !tasks[k].status.is_done() {
                names(&tasks[k], &mut found);
            }
        }
        found.sort_unstable();
        found.dedup();
        for name in found.drain(..) {
            *counts.entry(name).or_insert(0) += 1;
        }
    }
    counts
}

/// Lays out the rows of `view` over `tasks` (the live tasks), sorted.
pub(super) fn layout(
    tasks: &[Task],
    view: &View,
    filter: &Filter,
    today: Date,
    show_done_subtasks: bool,
) -> Vec<Layout> {
    let status = view.default_status();
    let matches: Vec<bool> = tasks
        .iter()
        .map(|t| view.holds(t, today) && filter.matches(t, status))
        .collect();
    let (top, mut children) = families(tasks);

    let mut rows: Vec<(Key, Layout)> = Vec::new();
    for i in top {
        let mut kids = children.remove(&i).unwrap_or_default();
        kids.sort_by_key(|&k| (tasks[k].created_at, tasks[k].short_id));
        let done = kids.iter().filter(|&&k| tasks[k].status.is_done()).count();
        let subtask_counts = (done, kids.len());
        if matches[i] {
            kids.retain(|&k| matches[k] || show_done_subtasks || !tasks[k].status.is_done());
            let key = view.key(&tasks[i], today);
            rows.push((
                key,
                Layout {
                    row: i,
                    context: false,
                    subtasks: kids.into_iter().map(|k| (k, matches[k])).collect(),
                    subtask_counts,
                },
            ));
        } else {
            kids.retain(|&k| matches[k]);
            let Some(key) = kids.iter().map(|&k| view.key(&tasks[k], today)).min() else {
                continue;
            };
            rows.push((
                key,
                Layout {
                    row: i,
                    context: true,
                    subtasks: kids.into_iter().map(|k| (k, true)).collect(),
                    subtask_counts,
                },
            ));
        }
    }
    rows.sort_by_key(|(key, _)| *key);
    rows.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ShortId, Status};
    use crate::service::Settings;
    use crate::service::test_support::*;

    type Shape = Vec<(u64, bool, Vec<u64>)>;

    /// The view as (short ID, context, subtask short IDs) per row.
    fn rows(service: &mut TaskService, view: &View, filter: &str) -> Shape {
        service
            .view(view, filter)
            .unwrap()
            .into_iter()
            .map(|row| {
                let subs = row.subtasks.iter().map(|t| t.short_id.get()).collect();
                (row.task.short_id.get(), row.context, subs)
            })
            .collect()
    }

    /// Rows with no subtasks, none of them context rows.
    fn plain(list: &[u64]) -> Shape {
        list.iter().map(|&n| (n, false, vec![])).collect()
    }

    fn ids(list: &[u64]) -> Vec<ShortId> {
        list.iter().map(|&n| ShortId::new(n).unwrap()).collect()
    }

    fn complete(service: &mut TaskService, id: u64) {
        service.complete(&ids(&[id]), false).unwrap();
    }

    /// Sets a done task's completion time.
    fn completed_at(service: &mut TaskService, id: u64, at: &str) {
        let mut task = by_short_id(service, id).unwrap();
        task.status = Status::Done {
            completed_at: ts(at),
        };
        save(service, &task);
    }

    fn project(name: &str) -> View {
        View::Project(ProjectName::new(name).unwrap())
    }

    fn tag(name: &str) -> View {
        View::Tag(TagName::new(name).unwrap())
    }

    #[test]
    fn today() {
        let (_tmp, mut s) = service();
        add(&mut s, "a due:2026-10-08");
        add(&mut s, "b due:today");
        add(&mut s, "c due:2026-10-10");
        add(&mut s, "d");
        add(&mut s, "e due:today");
        complete(&mut s, 5);
        assert_eq!(rows(&mut s, &View::Today, ""), plain(&[1, 2]));
    }

    #[test]
    fn overdue_comes_first() {
        let (_tmp, mut s) = service();
        add(&mut s, "a p:h due:today");
        add(&mut s, "b p:l due:2026-10-08");
        assert_eq!(rows(&mut s, &View::Today, ""), plain(&[2, 1]));
    }

    #[test]
    fn upcoming() {
        let (_tmp, mut s) = service();
        add(&mut s, "a due:2026-10-12");
        add(&mut s, "b p:l due:2026-10-10");
        add(&mut s, "c p:h due:2026-10-10");
        add(&mut s, "d due:today");
        add(&mut s, "e");
        assert_eq!(rows(&mut s, &View::Upcoming, ""), plain(&[3, 2, 1]));
    }

    #[test]
    fn inbox() {
        let (_tmp, mut s) = service();
        add(&mut s, "a");
        add(&mut s, "b @work");
        add(&mut s, "c");
        complete(&mut s, 3);
        add_under(&mut s, "d", 1).unwrap();
        assert_eq!(rows(&mut s, &View::Inbox, ""), vec![(1, false, vec![4])]);
    }

    #[test]
    fn default_sort() {
        let (_tmp, mut s) = service();
        add(&mut s, "a p:l");
        add(&mut s, "b p:h");
        add(&mut s, "c p:h due:2026-10-20");
        add(&mut s, "d p:h due:2026-10-15");
        add(&mut s, "e");
        assert_eq!(rows(&mut s, &View::All, ""), plain(&[4, 3, 2, 1, 5]));
    }

    #[test]
    fn project_any_case() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @Work");
        add(&mut s, "b @home");
        assert_eq!(rows(&mut s, &project("WORK"), ""), plain(&[1]));
    }

    #[test]
    fn missing_project_or_tag_is_empty() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work +x");
        assert_eq!(rows(&mut s, &project("nope"), ""), plain(&[]));
        assert_eq!(rows(&mut s, &tag("nope"), ""), plain(&[]));
    }

    #[test]
    fn tag_view() {
        let (_tmp, mut s) = service();
        add(&mut s, "a +a");
        add(&mut s, "b +b");
        assert_eq!(rows(&mut s, &tag("a"), ""), plain(&[1]));
    }

    #[test]
    fn done_newest_first() {
        let (_tmp, mut s) = service();
        for title in ["a", "b", "c"] {
            add(&mut s, title);
        }
        service_complete_all(&mut s, &[1, 2, 3]);
        completed_at(&mut s, 1, "2026-10-09T09:00:00.000Z");
        completed_at(&mut s, 2, "2026-10-09T11:00:00.000Z");
        completed_at(&mut s, 3, "2026-10-09T10:00:00.000Z");
        assert_eq!(rows(&mut s, &View::Done, ""), plain(&[2, 3, 1]));
    }

    fn service_complete_all(s: &mut TaskService, list: &[u64]) {
        s.complete(&ids(list), false).unwrap();
    }

    #[test]
    fn done_view_with_open_tasks() {
        let (_tmp, mut s) = service();
        add(&mut s, "a");
        add(&mut s, "b");
        complete(&mut s, 1);
        assert_eq!(rows(&mut s, &View::Done, "is:all"), plain(&[1, 2]));
        assert_eq!(rows(&mut s, &View::Done, "is:open"), plain(&[2]));
    }

    #[test]
    fn is_overrides_only_the_status() {
        let (_tmp, mut s) = service();
        add(&mut s, "a due:today");
        add(&mut s, "b due:2026-10-20");
        add(&mut s, "c due:today");
        service_complete_all(&mut s, &[1, 2]);
        assert_eq!(rows(&mut s, &View::Today, "is:done"), plain(&[1]));
    }

    #[test]
    fn filter_words() {
        let (_tmp, mut s) = service();
        add(&mut s, "Buy milk");
        add(&mut s, "Call mum");
        assert_eq!(rows(&mut s, &View::All, "MILK"), plain(&[1]));
        assert_eq!(rows(&mut s, &View::All, "  "), plain(&[1, 2]));
    }

    #[test]
    fn a_bad_filter_is_a_usage_error() {
        let (_tmp, mut s) = service();
        let err = s.view(&View::All, "p:x").unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err:?}");
    }

    #[test]
    fn deleted_tasks_are_never_shown() {
        let (_tmp, mut s) = service();
        add(&mut s, "a");
        add(&mut s, "b");
        s.delete(&ids(&[2]), false).unwrap();
        assert_eq!(rows(&mut s, &View::All, ""), plain(&[1]));
    }

    #[test]
    fn a_parent_that_does_not_match_is_a_context_row() {
        let (_tmp, mut s) = service();
        add(&mut s, "Parent");
        add_under(&mut s, "b due:today", 1).unwrap();
        add_under(&mut s, "c", 1).unwrap();
        assert_eq!(rows(&mut s, &View::Today, ""), vec![(1, true, vec![2])]);
    }

    #[test]
    fn a_matching_parent_shows_its_open_subtasks() {
        let (_tmp, mut s) = service();
        add(&mut s, "Parent due:today");
        add_under(&mut s, "b", 1).unwrap();
        add_under(&mut s, "c", 1).unwrap();
        complete(&mut s, 3);
        assert_eq!(rows(&mut s, &View::Today, ""), vec![(1, false, vec![2, 3])]);

        let settings = Settings {
            show_done_subtasks: false,
            ..Settings::default()
        };
        let (_tmp, mut s) = service_with(settings);
        add(&mut s, "Parent due:today");
        add_under(&mut s, "b", 1).unwrap();
        add_under(&mut s, "c", 1).unwrap();
        complete(&mut s, 3);
        assert_eq!(rows(&mut s, &View::Today, ""), vec![(1, false, vec![2])]);
    }

    #[test]
    fn done_subtasks_that_match_are_shown_even_when_hidden_by_setting() {
        let settings = Settings {
            show_done_subtasks: false,
            ..Settings::default()
        };
        let (_tmp, mut s) = service_with(settings);
        add(&mut s, "a");
        add_under(&mut s, "b", 1).unwrap();
        add(&mut s, "c");
        add_under(&mut s, "d", 3).unwrap();
        service_complete_all(&mut s, &[2, 4, 3]);
        completed_at(&mut s, 3, "2026-10-09T11:00:00.000Z");
        assert_eq!(
            rows(&mut s, &View::Done, ""),
            vec![(3, false, vec![4]), (1, true, vec![2])]
        );
        assert_eq!(
            rows(&mut s, &View::All, "is:all"),
            vec![(1, false, vec![2]), (3, false, vec![4])]
        );
    }

    #[test]
    fn matching_subtask_under_matching_parent_once() {
        let (_tmp, mut s) = service();
        add(&mut s, "milk run");
        add_under(&mut s, "milk", 1).unwrap();
        assert_eq!(rows(&mut s, &View::All, "milk"), vec![(1, false, vec![2])]);
    }

    #[test]
    fn a_context_row_sorts_by_its_subtask_in_today() {
        let (_tmp, mut s) = service();
        add(&mut s, "a p:h due:today");
        add(&mut s, "Parent");
        add_under(&mut s, "c due:2026-10-08", 2).unwrap();
        assert_eq!(
            rows(&mut s, &View::Today, ""),
            vec![(2, true, vec![3]), (1, false, vec![])]
        );
    }

    #[test]
    fn a_context_row_sorts_by_its_subtask_in_upcoming() {
        let (_tmp, mut s) = service();
        add(&mut s, "Parent due:2026-10-05");
        add_under(&mut s, "b due:2026-10-11", 1).unwrap();
        add(&mut s, "c due:2026-10-12");
        add(&mut s, "d due:2026-10-10");
        assert_eq!(
            rows(&mut s, &View::Upcoming, ""),
            vec![(4, false, vec![]), (1, true, vec![2]), (3, false, vec![])]
        );
    }

    #[test]
    fn subtasks_oldest_first() {
        let (_tmp, mut s) = service();
        add(&mut s, "Parent");
        for title in ["b", "c", "d"] {
            add_under(&mut s, title, 1).unwrap();
        }
        assert_eq!(
            rows(&mut s, &View::All, ""),
            vec![(1, false, vec![2, 3, 4])]
        );
    }

    #[test]
    fn orphaned_subtask_is_a_plain_row() {
        let (_tmp, mut s) = service();
        add(&mut s, "Parent");
        add_under(&mut s, "b", 1).unwrap();
        let mut parent = by_short_id(&mut s, 1).unwrap();
        parent.deleted_at = Some(now());
        save(&mut s, &parent);
        assert_eq!(rows(&mut s, &View::All, ""), plain(&[2]));
    }

    #[test]
    fn deeper_nesting_is_shown_not_dropped() {
        // Only a hand-edited database can nest two levels or make a task
        // its own parent (I1); such tasks are shown as plain rows.
        let (_tmp, mut s) = service();
        add(&mut s, "Parent");
        add_under(&mut s, "b", 1).unwrap();
        add(&mut s, "c");
        add(&mut s, "d");
        let sub = by_short_id(&mut s, 2).unwrap();
        let mut grandchild = by_short_id(&mut s, 3).unwrap();
        grandchild.parent = Some(sub.id);
        save(&mut s, &grandchild);
        let mut own = by_short_id(&mut s, 4).unwrap();
        own.parent = Some(own.id);
        save(&mut s, &own);
        assert_eq!(
            rows(&mut s, &View::All, ""),
            vec![(1, false, vec![2]), (3, false, vec![]), (4, false, vec![])]
        );
        assert_eq!(s.view(&View::All, "").unwrap().len(), 3);
    }

    #[test]
    fn counts_cover_hidden_subtasks() {
        let (_tmp, mut s) = service();
        add(&mut s, "Shopping");
        for title in ["milk", "bread", "eggs"] {
            add_under(&mut s, title, 1).unwrap();
        }
        s.complete(&ids(&[4]), false).unwrap();
        let rows = s.view(&View::All, "milk").unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].context);
        assert_eq!(rows[0].subtasks.len(), 1);
        assert_eq!(rows[0].subtask_counts, (1, 3));
    }

    #[test]
    fn counts_without_subtasks() {
        let (_tmp, mut s) = service();
        add(&mut s, "a");
        assert_eq!(s.view(&View::All, "").unwrap()[0].subtask_counts, (0, 0));
    }

    #[test]
    fn views_write_nothing() {
        let (_tmp, mut s) = service();
        add(&mut s, "a");
        s.view(&View::All, "").unwrap();
        assert_eq!(s.undo().unwrap().as_deref(), Some("add 1"));
    }

    fn project_counts(s: &mut TaskService) -> Vec<(String, usize)> {
        let list = s.projects().unwrap();
        list.into_iter()
            .map(|(p, c)| (p.name.as_str().to_string(), c))
            .collect()
    }

    fn tag_counts(s: &mut TaskService) -> Vec<(String, usize)> {
        let list = s.tags().unwrap();
        list.into_iter()
            .map(|(n, c)| (n.as_str().to_string(), c))
            .collect()
    }

    fn named(list: &[(&str, usize)]) -> Vec<(String, usize)> {
        list.iter().map(|&(n, c)| (n.to_string(), c)).collect()
    }

    #[test]
    fn projects_with_counts() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @Work");
        add(&mut s, "b @work");
        add(&mut s, "c @home");
        assert_eq!(project_counts(&mut s), named(&[("home", 1), ("Work", 2)]));
    }

    #[test]
    fn projects_carry_their_id() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work");
        add(&mut s, "b @home");
        let projects = s.projects().unwrap();
        assert_eq!(projects.len(), 2);
        for (project, _) in projects {
            let stored = project_named(&mut s, project.name.as_str()).unwrap();
            assert_eq!(project.id, stored.id, "{}", project.name);
        }
    }

    #[test]
    fn projects_sorted_ignoring_case() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @beta");
        add(&mut s, "b @Alpha");
        assert_eq!(project_counts(&mut s), named(&[("Alpha", 1), ("beta", 1)]));
    }

    #[test]
    fn tag_counts_are_rows() {
        let (_tmp, mut s) = service();
        add(&mut s, "Parent");
        add_under(&mut s, "b +a", 1).unwrap();
        add_under(&mut s, "c +a", 1).unwrap();
        assert_eq!(tag_counts(&mut s), named(&[("a", 1)]));
        add(&mut s, "d +a");
        assert_eq!(tag_counts(&mut s), named(&[("a", 2)]));
    }

    #[test]
    fn counts_equal_the_views() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work +x");
        add_under(&mut s, "b +y", 1).unwrap();
        add(&mut s, "c @home +y +x");
        add(&mut s, "d @home +z");
        complete(&mut s, 4);
        add(&mut s, "e +z");
        let projects = s.projects().unwrap();
        assert_eq!(projects.len(), 2);
        for (project, count) in projects {
            let view = View::Project(project.name);
            assert_eq!(s.view(&view, "").unwrap().len(), count);
        }
        let tags = s.tags().unwrap();
        assert_eq!(tags.len(), 3);
        for (name, count) in tags {
            assert_eq!(s.view(&View::Tag(name), "").unwrap().len(), count);
        }
    }

    #[test]
    fn names_without_open_rows_are_hidden() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @old +x");
        complete(&mut s, 1);
        add(&mut s, "b @gone +y");
        s.delete(&ids(&[2]), false).unwrap();
        add(&mut s, "c @live");
        assert_eq!(project_counts(&mut s), named(&[("live", 1)]));
        assert_eq!(tag_counts(&mut s), named(&[]));
    }

    /// Runs a count (`projects()`, `tags()`) for the timing test.
    type Count = fn(&mut TaskService) -> usize;

    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "timing: cargo test --release --lib views_are_fast_enough -- --nocapture"
    )]
    fn views_are_fast_enough() {
        let (_tmp, mut s) = service();
        let (project, tag) = seed_10k(&mut s);
        let load = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                #[allow(clippy::redundant_closure_for_method_calls)]
                let tasks = s.store.read(|r| r.live_tasks()).unwrap();
                assert_eq!(tasks.len(), 10_000);
                start.elapsed()
            })
            .min()
            .unwrap();
        eprintln!("loading 10,000 live tasks: best of 5 {load:?}");
        let cases = [
            (View::Today, ""),
            (View::Upcoming, ""),
            (View::Inbox, ""),
            (View::All, ""),
            (View::Done, ""),
            (View::Project(project), ""),
            (View::Tag(tag), ""),
            (View::All, "task 1"),
        ];
        let mut slow = Vec::new();
        // `fdo projects` / `fdo tags` (and the TUI sidebar) count every name.
        let counts: [(&str, Count); 2] = [
            ("projects()", |s| s.projects().unwrap().len()),
            ("tags()", |s| s.tags().unwrap().len()),
        ];
        for (what, run) in counts {
            let names = run(&mut s); // warm-up
            let best = (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    run(&mut s);
                    start.elapsed()
                })
                .min()
                .unwrap();
            eprintln!("{what}: {names} names, best of 5 {best:?}");
            if best >= std::time::Duration::from_millis(50) {
                slow.push(format!("{what}: {best:?}"));
            }
        }
        for (view, filter) in &cases {
            let rows = s.view(view, filter).unwrap().len(); // warm-up
            let best = (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    s.view(view, filter).unwrap();
                    start.elapsed()
                })
                .min()
                .unwrap();
            eprintln!("{view:?} {filter:?}: {rows} rows, best of 5 {best:?}");
            if best >= std::time::Duration::from_millis(50) {
                slow.push(format!("{view:?} {filter:?}: {best:?}"));
            }
        }
        assert!(slow.is_empty(), "over 50 ms: {slow:?}");
    }

    /// The CLI's `work_week`: 1 overdue @work, 2 due today @work with a done
    /// subtask 3 and an open one 4 due later, and 5 in the inbox.
    fn work_week(s: &mut TaskService) {
        add(s, "Fix login bug @work +backend p:h due:2026-10-04");
        add(s, "Write tests @work due:today");
        add_under(s, "unit", 2).unwrap();
        add_under(s, "integration due:2026-10-15", 2).unwrap();
        complete(s, 3);
        add(s, "Buy milk");
    }

    #[test]
    fn overview_counts_views_projects_and_tags() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let overview = s.overview().unwrap();
        let count = |s: &mut TaskService, view: View| matched_count(&s.view(&view, "").unwrap());
        assert_eq!(overview.today, count(&mut s, View::Today));
        assert_eq!(overview.upcoming, count(&mut s, View::Upcoming));
        assert_eq!(overview.inbox, count(&mut s, View::Inbox));
        assert_eq!(overview.all, count(&mut s, View::All));
        assert_eq!(overview.today, 2);
        assert_eq!(overview.inbox, 1);
        // Projects and tags count their matching tasks, as their views do.
        for (project, n) in &overview.projects {
            let view = View::Project(project.name.clone());
            assert_eq!(*n, count(&mut s, view), "{}", project.name);
        }
        for (tag, n) in &overview.tags {
            assert_eq!(*n, count(&mut s, View::Tag(tag.clone())), "{tag}");
        }
        let names: Vec<_> = overview.projects.iter().map(|(p, _)| p.clone()).collect();
        let cli: Vec<_> = s.projects().unwrap().into_iter().map(|(p, _)| p).collect();
        assert_eq!(names, cli);
        // work: 1, 2 and its open subtask 4 (3 is done).
        assert_eq!(overview.projects[0].1, 3);
    }

    #[test]
    fn views_with_overview_match_separate_calls() {
        let (_tmp, mut s) = service();
        work_week(&mut s);
        let requests = [(View::Today, ""), (View::Done, ""), (View::All, "is:all")];
        let (rows, overview) = s.views_with_overview(&requests).unwrap();
        assert_eq!(rows.len(), 3);
        for ((view, filter), got) in requests.iter().zip(&rows) {
            assert_eq!(*got, s.view(view, filter).unwrap(), "{view:?} {filter}");
        }
        assert_eq!(overview, s.overview().unwrap());
    }

    #[test]
    fn matched_count_skips_context_rows_and_unmatched_subtasks() {
        let (_tmp, mut s) = service();
        add(&mut s, "Plan trip");
        add_under(&mut s, "book flights due:today", 1).unwrap();
        add_under(&mut s, "pack", 1).unwrap();
        let rows = s.view(&View::Today, "").unwrap();
        assert!(rows[0].context);
        assert_eq!(matched_count(&rows), 1);
    }
}
