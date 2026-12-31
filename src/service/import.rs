//! `fdo import`: an export file checked, then merged into the list or
//! replacing it.

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use jiff::civil::Date;

use super::{TaskService, ensure_tag};
use crate::clock::truncate_to_millis;
use crate::error::{Error, Result};
use crate::exchange::{
    ExportFile, PriorityName, ProjectRecord, RecurrenceJson, StatusName, TaskRecord,
};
use crate::model::{
    Priority, Project, ProjectId, ProjectName, ProjectRef, RecurRule, Recurrence, Schedule,
    ShortId, Status, TagName, Task, TaskId, Title,
};
use crate::store::Writer;

/// A task from the file, checked; it has no short ID or project name yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileTask {
    pub id: TaskId,
    pub title: Title,
    pub notes: Option<String>,
    pub status: Status,
    pub priority: Option<Priority>,
    pub schedule: Schedule,
    pub project: Option<ProjectId>,
    pub parent: Option<TaskId>,
    pub tags: BTreeSet<TagName>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
    /// Where it is in the file: `tasks[3]`.
    pub path: String,
}

/// A file whose every value is valid and whose rows agree with each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Checked {
    /// Each project with its path (`projects[0]`).
    pub projects: Vec<(Project, String)>,
    pub tasks: Vec<FileTask>,
}

/// Checks every value in `file` and how its rows refer to each other: IDs,
/// names, titles, tags, dates, timestamps, done/completed, recurrence, the
/// project and parent each task names, and the subtask rules (one level,
/// the parent's project, no open subtask under a done task).
///
/// # Errors
///
/// Every problem as `<path>: <message>`, in file order.
pub(super) fn check_file(file: &ExportFile) -> Result<Checked, Vec<String>> {
    let mut checker = FileChecker::default();
    let exported_at = checker.timestamp(Row::Header, "exported_at", &file.exported_at);
    let projects: Vec<Result<Project, Bad>> = file
        .projects
        .iter()
        .enumerate()
        .map(|(i, record)| checker.project(i, record))
        .collect();
    checker.live_names(&file.projects);
    // A task may name a parent further down the file.
    checker.task_ids = file
        .tasks
        .iter()
        .filter_map(|record| TaskId::parse(&record.id).map(|id| id.to_string()))
        .collect();
    let tasks: Vec<Result<FileTask, Bad>> = file
        .tasks
        .iter()
        .enumerate()
        .map(|(i, record)| checker.task(i, record))
        .collect();
    let all_valid = exported_at.is_ok()
        && projects.iter().all(Result::is_ok)
        && tasks.iter().all(Result::is_ok);
    let projects: Vec<Project> = projects.into_iter().flatten().collect();
    let tasks: Vec<FileTask> = tasks.into_iter().flatten().collect();
    if all_valid {
        checker.relations(&tasks);
    }
    if !checker.problems.is_empty() {
        checker.problems.sort_by_key(|(row, seq, _)| (*row, *seq));
        return Err(checker
            .problems
            .into_iter()
            .map(|(_, _, text)| text)
            .collect());
    }
    let projects = projects
        .into_iter()
        .enumerate()
        .map(|(i, project)| (project, format!("projects[{i}]")))
        .collect();
    Ok(Checked { projects, tasks })
}

/// A value that didn't check; its problem has been reported already.
struct Bad;

/// Which row a problem is in, for sorting problems into file order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    Header,
    Project(usize),
    Task(usize),
}

#[derive(Default)]
struct FileChecker {
    /// Each problem with its row and the order it was found in.
    problems: Vec<(Row, usize, String)>,
    /// Each project ID (in canonical form) and its row.
    project_rows: HashMap<String, usize>,
    /// Each task ID and its row.
    task_rows: HashMap<String, usize>,
    /// Every valid task ID in the file, for parent references.
    task_ids: HashSet<String>,
}

impl FileChecker {
    fn report(&mut self, row: Row, text: String) -> Bad {
        let seq = self.problems.len();
        self.problems.push((row, seq, text));
        Bad
    }

    fn timestamp(&mut self, row: Row, path: &str, text: &str) -> Result<Timestamp, Bad> {
        let at = text
            .parse::<Timestamp>()
            .map(truncate_to_millis)
            .map_err(|_| {
                self.report(
                row,
                format!(
                    "{path}: {text:?} is not a timestamp (RFC 3339, e.g. 2026-10-06T09:15:02.123Z)"
                ),
            )
            })?;
        self.storable(
            row,
            path,
            text,
            at.to_zoned_datetime(jiff::tz::TimeZone::UTC).year(),
        )?;
        Ok(at)
    }

    /// The database stores four-digit years only (and reads nothing else
    /// back), so a year before 0000 is refused here.
    fn storable(&mut self, row: Row, path: &str, text: &str, year: i16) -> Result<(), Bad> {
        if (0..=9999).contains(&year) {
            Ok(())
        } else {
            Err(self.report(
                row,
                format!("{path}: {text:?} is outside the years 0000 to 9999"),
            ))
        }
    }

    fn optional_timestamp(
        &mut self,
        row: Row,
        path: &str,
        text: Option<&str>,
    ) -> Result<Option<Timestamp>, Bad> {
        text.map(|text| self.timestamp(row, path, text)).transpose()
    }

    fn date(&mut self, row: Row, path: &str, text: &str) -> Result<Date, Bad> {
        let date = text.parse::<Date>().map_err(|_| {
            self.report(row, format!("{path}: {text:?} is not a date (YYYY-MM-DD)"))
        })?;
        self.storable(row, path, text, date.year())?;
        Ok(date)
    }

    /// A row's own ID: valid, and not used by an earlier row of its kind.
    fn id<T: std::fmt::Display>(
        &mut self,
        row: Row,
        path: &str,
        text: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<T, Bad> {
        let id = parse(text)
            .ok_or_else(|| self.report(row, format!("{path}.id: {text:?} is not an ID")))?;
        let (rows, kind, n) = match row {
            Row::Project(n) => (&mut self.project_rows, "projects", n),
            Row::Task(n) => (&mut self.task_rows, "tasks", n),
            // The header has no ID of its own.
            Row::Header => return Ok(id),
        };
        if let Some(first) = rows.get(&id.to_string()).copied() {
            return Err(self.report(
                row,
                format!("{path}.id: appears twice (also {kind}[{first}])"),
            ));
        }
        rows.insert(id.to_string(), n);
        Ok(id)
    }

    fn project(&mut self, i: usize, record: &ProjectRecord) -> Result<Project, Bad> {
        let row = Row::Project(i);
        let path = format!("projects[{i}]");
        let id = self.id(row, &path, &record.id, ProjectId::parse);
        let name = ProjectName::new(&record.name).ok_or_else(|| {
            self.report(
                row,
                format!("{path}.name: {:?} is not a project name", record.name),
            )
        });
        let created_at = self.timestamp(row, &format!("{path}.created_at"), &record.created_at);
        let updated_at = self.timestamp(row, &format!("{path}.updated_at"), &record.updated_at);
        let deleted_at = self.optional_timestamp(
            row,
            &format!("{path}.deleted_at"),
            record.deleted_at.as_deref(),
        );
        Ok(Project {
            id: id?,
            name: name?,
            created_at: created_at?,
            updated_at: updated_at?,
            deleted_at: deleted_at?,
        })
    }

    /// Live projects' names are unique, ignoring case.
    fn live_names(&mut self, projects: &[ProjectRecord]) {
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (i, record) in projects.iter().enumerate() {
            if record.deleted_at.is_some() || ProjectName::new(&record.name).is_none() {
                continue;
            }
            let key = record.name.to_lowercase();
            if let Some(first) = seen.get(&key) {
                let text = format!(
                    "projects[{i}].name: {:?} is also the name of projects[{first}]",
                    record.name
                );
                self.report(Row::Project(i), text);
            } else {
                seen.insert(key, i);
            }
        }
    }

    fn task(&mut self, i: usize, record: &TaskRecord) -> Result<FileTask, Bad> {
        let row = Row::Task(i);
        let path = format!("tasks[{i}]");
        let id = self.id(row, &path, &record.id, TaskId::parse);
        let title = Title::new(&record.title).ok_or_else(|| {
            self.report(
                row,
                format!("{path}.title: a title needs visible text and at most 500 characters"),
            )
        });
        let status = self.status(row, &path, record);
        let schedule = self.schedule(row, &path, record);
        let tags = self.tags(row, &path, &record.tags);
        let project = self.reference(row, &path, "project_id", record.project_id.as_deref());
        let parent = self.reference(row, &path, "parent_id", record.parent_id.as_deref());
        let created_at = self.timestamp(row, &format!("{path}.created_at"), &record.created_at);
        let updated_at = self.timestamp(row, &format!("{path}.updated_at"), &record.updated_at);
        let deleted_at = self.optional_timestamp(
            row,
            &format!("{path}.deleted_at"),
            record.deleted_at.as_deref(),
        );
        Ok(FileTask {
            id: id?,
            title: title?,
            notes: record.notes.clone(),
            status: status?,
            priority: record.priority.map(|priority| match priority {
                PriorityName::High => Priority::High,
                PriorityName::Med => Priority::Med,
                PriorityName::Low => Priority::Low,
            }),
            schedule: schedule?,
            project: project?.and_then(|id| ProjectId::parse(&id)),
            parent: parent?.and_then(|id| TaskId::parse(&id)),
            tags: tags?,
            created_at: created_at?,
            updated_at: updated_at?,
            deleted_at: deleted_at?,
            path,
        })
    }

    /// `status` and `completed_at` agree: done exactly when completed.
    fn status(&mut self, row: Row, path: &str, record: &TaskRecord) -> Result<Status, Bad> {
        let completed_at = self.optional_timestamp(
            row,
            &format!("{path}.completed_at"),
            record.completed_at.as_deref(),
        )?;
        match (record.status, completed_at) {
            (StatusName::Open, None) => Ok(Status::Open),
            (StatusName::Done, Some(completed_at)) => Ok(Status::Done { completed_at }),
            (StatusName::Open, Some(_)) => Err(self.report(
                row,
                format!("{path}.completed_at: an open task has no completed_at"),
            )),
            (StatusName::Done, None) => Err(self.report(
                row,
                format!("{path}.completed_at: a done task needs completed_at"),
            )),
        }
    }

    /// The due date and recurrence: a repeating task has a due date and
    /// isn't a subtask.
    fn schedule(&mut self, row: Row, path: &str, record: &TaskRecord) -> Result<Schedule, Bad> {
        let due = record
            .due
            .as_deref()
            .map(|text| self.date(row, &format!("{path}.due"), text))
            .transpose();
        let recurrence = record
            .recurrence
            .as_ref()
            .map(|json| self.recurrence(row, path, json, record))
            .transpose();
        match (due?, recurrence?) {
            (None, None) => Ok(Schedule::Unscheduled),
            (Some(due), None) => Ok(Schedule::Due(due)),
            (Some(due), Some(recurrence)) => Ok(Schedule::Recurring { due, recurrence }),
            (None, Some(_)) => Err(Bad),
        }
    }

    fn recurrence(
        &mut self,
        row: Row,
        path: &str,
        json: &RecurrenceJson,
        record: &TaskRecord,
    ) -> Result<Recurrence, Bad> {
        let rule = RecurRule::from_canonical(&json.rule).ok_or_else(|| {
            self.report(
                row,
                format!(
                    "{path}.recurrence.rule: {:?} is not a repeat rule",
                    json.rule
                ),
            )
        });
        let anchor = self.date(row, &format!("{path}.recurrence.anchor"), &json.anchor);
        let mut bad = false;
        if record.due.is_none() {
            self.report(
                row,
                format!("{path}.recurrence: a repeating task needs a due date"),
            );
            bad = true;
        }
        if record.parent_id.is_some() {
            self.report(row, format!("{path}.recurrence: subtasks cannot repeat"));
            bad = true;
        }
        let recurrence = Recurrence {
            rule: rule?,
            anchor: anchor?,
        };
        if bad { Err(Bad) } else { Ok(recurrence) }
    }

    fn tags(&mut self, row: Row, path: &str, names: &[String]) -> Result<BTreeSet<TagName>, Bad> {
        let mut tags = BTreeSet::new();
        let mut bad = false;
        for (k, text) in names.iter().enumerate() {
            if let Some(tag) = TagName::new(text) {
                tags.insert(tag);
            } else {
                self.report(row, format!("{path}.tags[{k}]: {text:?} is not a tag name"));
                bad = true;
            }
        }
        if bad { Err(Bad) } else { Ok(tags) }
    }

    /// A task's `project_id` or `parent_id`: the ID of a row in the file,
    /// in canonical form.
    fn reference(
        &mut self,
        row: Row,
        path: &str,
        field: &str,
        text: Option<&str>,
    ) -> Result<Option<String>, Bad> {
        let Some(text) = text else {
            return Ok(None);
        };
        let project = field == "project_id";
        let canonical = if project {
            ProjectId::parse(text).map(|id| id.to_string())
        } else {
            TaskId::parse(text).map(|id| id.to_string())
        };
        let canonical = canonical
            .ok_or_else(|| self.report(row, format!("{path}.{field}: {text:?} is not an ID")))?;
        let (known, kind) = if project {
            (self.project_rows.contains_key(&canonical), "project")
        } else {
            (self.task_ids.contains(&canonical), "task")
        };
        if !known {
            return Err(self.report(
                row,
                format!("{path}.{field}: no {kind} {text:?} in the file"),
            ));
        }
        Ok(Some(canonical))
    }

    /// For live subtasks of live parents: the parent is top-level, the
    /// subtask is in its project, and a done parent has no open subtask.
    /// Deleted subtasks may break those rules (they don't follow their
    /// parent's later changes), so for them only a loop of parents is
    /// refused. Runs once every row is valid, so `tasks` holds every row at
    /// its file index.
    fn relations(&mut self, tasks: &[FileTask]) {
        for (i, task) in tasks.iter().enumerate() {
            let Some(parent_id) = task.parent else {
                continue;
            };
            let Some(&j) = self.task_rows.get(&parent_id.to_string()) else {
                continue;
            };
            let parent = &tasks[j];
            let live = task.deleted_at.is_none() && parent.deleted_at.is_none();
            if !live {
                if self.loops(tasks, i) {
                    self.report(
                        Row::Task(i),
                        format!("tasks[{i}].parent_id: its parents loop back to it"),
                    );
                }
                continue;
            }
            if parent.parent.is_some() {
                self.report(
                    Row::Task(i),
                    format!("tasks[{i}].parent_id: tasks[{j}] is itself a subtask"),
                );
            } else if parent.project != task.project {
                self.report(
                    Row::Task(i),
                    format!(
                        "tasks[{i}].project_id: a subtask must be in its parent's project (tasks[{j}])"
                    ),
                );
            }
            if parent.status.is_done() && !task.status.is_done() {
                self.report(
                    Row::Task(j),
                    format!("tasks[{j}].status: a done task has an open subtask (tasks[{i}])"),
                );
            }
        }
    }

    /// Whether following parents from `tasks[start]` comes back to it.
    fn loops(&self, tasks: &[FileTask], start: usize) -> bool {
        let mut at = start;
        for _ in 0..tasks.len() {
            let Some(next) = tasks[at]
                .parent
                .and_then(|parent| self.task_rows.get(&parent.to_string()).copied())
            else {
                return false;
            };
            if next == start {
                return true;
            }
            at = next;
        }
        false
    }
}

// ---- deciding and writing ------------------------------------------------

/// How an import treats the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Rows are matched by ID; the newer edit wins; new rows are added.
    Merge,
    /// The list becomes the file: the file wins, the rest is deleted.
    Replace,
}

/// What an import did, counted in tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    /// Tasks soft-deleted because they weren't in the file (replace only).
    pub deleted: usize,
}

impl TaskService {
    /// Imports `file` (named `name` in messages and in the undo list) into
    /// the list, as one operation: either everything is written, or nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Import`] with every problem in the file, or every rule the
    /// merged list would break; database errors.
    pub fn import(
        &mut self,
        file: &ExportFile,
        mode: ImportMode,
        name: &str,
    ) -> Result<ImportReport> {
        let rejected = |problems| Error::Import {
            file: name.to_string(),
            problems,
            hint: "nothing was imported",
        };
        let checked = check_file(file).map_err(rejected)?;
        let moment = self.clock.moment();
        let op = self.operation(&format!("import {name}"), moment);
        self.store.write(&op, |w| {
            let (projects, tasks) = {
                let r = w.reader();
                (r.all_projects()?, r.all_tasks()?)
            };
            let plan = decide(&checked, &projects, &tasks, mode, moment.now).map_err(rejected)?;
            apply(w, plan, moment.now)
        })
    }
}

/// Whether a row is new or replaces a local one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Insert,
    /// `renamed`: its name changes, so it is written in two steps.
    Update {
        renamed: bool,
    },
}

/// A task to write: local short ID for an update, `None` for an insert.
struct PlannedTask {
    task: FileTask,
    short_id: Option<ShortId>,
}

/// Everything an import will write, decided before writing anything.
struct Plan {
    projects: Vec<(Project, Change)>,
    tasks: Vec<PlannedTask>,
    /// Every project's name after the import, by ID (for the tasks' refs).
    names: HashMap<ProjectId, ProjectName>,
    report: ImportReport,
}

/// Decides each row of the file against the local rows (deleted ones
/// included), then checks the merged list still keeps the subtask rules
/// and unique live project names. A row whose stored values wouldn't change
/// isn't written. With [`ImportMode::Replace`], every file row wins and
/// every live local row not in the file is deleted at `now`.
fn decide(
    checked: &Checked,
    local_projects: &[Project],
    local_tasks: &[Task],
    mode: ImportMode,
    now: Timestamp,
) -> std::result::Result<Plan, Vec<String>> {
    let replace = mode == ImportMode::Replace;
    let wins = |file: Timestamp, local: Timestamp| mode == ImportMode::Replace || file > local;

    let ProjectPlan {
        all: projects,
        ids: project_ids,
        writes: planned_projects,
    } = decide_projects(&checked.projects, local_projects, mode, now);

    // Tasks: by ID.
    let local_by_id: HashMap<TaskId, &Task> = local_tasks.iter().map(|t| (t.id, t)).collect();
    let mut report = ImportReport::default();
    let mut planned_tasks = Vec::new();
    for incoming in &checked.tasks {
        let mut task = incoming.clone();
        task.project = task.project.and_then(|id| project_ids.get(&id).copied());
        match local_by_id.get(&task.id) {
            Some(local)
                if !wins(task.updated_at, local.updated_at)
                    || file_task(local, &task.path) == task =>
            {
                report.unchanged += 1;
            }
            Some(local) => {
                report.updated += 1;
                planned_tasks.push(PlannedTask {
                    task,
                    short_id: Some(local.short_id),
                });
            }
            None => {
                report.added += 1;
                planned_tasks.push(PlannedTask {
                    task,
                    short_id: None,
                });
            }
        }
    }

    if replace {
        let in_file: HashSet<TaskId> = checked.tasks.iter().map(|t| t.id).collect();
        for local in local_tasks {
            if !local.is_deleted() && !in_file.contains(&local.id) {
                let mut task = file_task(local, "");
                task.deleted_at = Some(now);
                task.updated_at = now;
                report.deleted += 1;
                planned_tasks.push(PlannedTask {
                    task,
                    short_id: Some(local.short_id),
                });
            }
        }
    }

    let changed: HashSet<ProjectId> = planned_projects.iter().map(|(p, _)| p.id).collect();
    let problems = merged_problems(&projects, &changed, local_tasks, &planned_tasks);
    if !problems.is_empty() {
        return Err(problems);
    }
    let names = projects.into_iter().map(|p| (p.id, p.name)).collect();
    Ok(Plan {
        projects: planned_projects,
        tasks: planned_tasks,
        names,
        report,
    })
}

/// The projects after an import.
struct ProjectPlan {
    /// Every project as it will be.
    all: Vec<Project>,
    /// Each file project ID and the ID of the row it ends up as.
    ids: HashMap<ProjectId, ProjectId>,
    /// The rows to write.
    writes: Vec<(Project, Change)>,
}

/// Decides the projects: a file project matches a local one by ID, else a
/// live one by name ignoring case; with [`ImportMode::Replace`] the file wins
/// and every live local project it doesn't match is deleted at `now`.
fn decide_projects(
    incoming_projects: &[(Project, String)],
    local_projects: &[Project],
    mode: ImportMode,
    now: Timestamp,
) -> ProjectPlan {
    let replace = mode == ImportMode::Replace;
    let wins = |file: Timestamp, local: Timestamp| replace || file > local;
    let mut projects: Vec<Project> = local_projects.to_vec();
    let mut project_ids: HashMap<ProjectId, ProjectId> = HashMap::new();
    let mut planned_projects = Vec::new();
    let mut matched: HashSet<ProjectId> = HashSet::new();
    // Every ID match first, so a name match can't claim a row that another
    // file project is (the same row under its new name).
    let mut locals: Vec<Option<usize>> = incoming_projects
        .iter()
        .map(|(incoming, _)| projects.iter().position(|p| p.id == incoming.id))
        .collect();
    let mut claimed: HashSet<ProjectId> =
        locals.iter().flatten().map(|&k| projects[k].id).collect();
    for (n, (incoming, _)) in incoming_projects.iter().enumerate() {
        if locals[n].is_some() || incoming.is_deleted() {
            continue;
        }
        locals[n] = projects.iter().position(|p| {
            !p.is_deleted()
                && !claimed.contains(&p.id)
                && p.name.as_str().eq_ignore_ascii_case(incoming.name.as_str())
        });
        if let Some(k) = locals[n] {
            claimed.insert(projects[k].id);
        }
    }
    for ((incoming, _), local) in incoming_projects.iter().zip(locals) {
        if let Some(k) = local {
            project_ids.insert(incoming.id, projects[k].id);
            matched.insert(projects[k].id);
            if wins(incoming.updated_at, projects[k].updated_at) {
                let project = &mut projects[k];
                let before = project.clone();
                project.name = incoming.name.clone();
                project.updated_at = incoming.updated_at;
                project.deleted_at = incoming.deleted_at;
                if *project != before {
                    let renamed = project.name != before.name;
                    planned_projects.push((project.clone(), Change::Update { renamed }));
                }
            }
        } else {
            project_ids.insert(incoming.id, incoming.id);
            matched.insert(incoming.id);
            projects.push(incoming.clone());
            planned_projects.push((incoming.clone(), Change::Insert));
        }
    }
    if replace {
        for project in &mut projects {
            if !project.is_deleted() && !matched.contains(&project.id) {
                project.deleted_at = Some(now);
                project.updated_at = now;
                planned_projects.push((project.clone(), Change::Update { renamed: false }));
            }
        }
    }

    ProjectPlan {
        all: projects,
        ids: project_ids,
        writes: planned_projects,
    }
}

/// One task of the merged list, as the rules see it.
struct Node {
    parent: Option<TaskId>,
    project: Option<ProjectId>,
    done: bool,
    deleted: bool,
    /// `task 12 "Fix login"`, or `tasks[3] "Fix login"` for a new one.
    who: String,
}

/// The rules the merged list would break, each as `<who> <what>`. A name
/// clash names the spelling of the project the import `changed`.
fn merged_problems(
    projects: &[Project],
    changed: &HashSet<ProjectId>,
    local: &[Task],
    planned: &[PlannedTask],
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut live: Vec<&Project> = projects.iter().filter(|p| !p.is_deleted()).collect();
    live.sort_by_key(|p| changed.contains(&p.id));
    for project in live {
        let count = names
            .entry(project.name.as_str().to_lowercase())
            .or_default();
        *count += 1;
        if *count == 2 {
            problems.push(format!(
                "two live projects would be named {:?}",
                project.name.as_str()
            ));
        }
    }
    let deleted_projects: HashMap<ProjectId, &ProjectName> = projects
        .iter()
        .filter(|p| p.is_deleted())
        .map(|p| (p.id, &p.name))
        .collect();

    // The merged tasks, in a stable order: local ones, then new ones.
    let mut order: Vec<TaskId> = local.iter().map(|t| t.id).collect();
    let mut nodes: HashMap<TaskId, Node> = local
        .iter()
        .map(|t| {
            let node = Node {
                parent: t.parent,
                project: t.project.as_ref().map(|p| p.id),
                done: t.status.is_done(),
                deleted: t.is_deleted(),
                who: format!("task {} {:?}", t.short_id.get(), t.title.as_str()),
            };
            (t.id, node)
        })
        .collect();
    for planned in planned {
        let task = &planned.task;
        let who = if let Some(short_id) = planned.short_id {
            format!("task {} {:?}", short_id.get(), task.title.as_str())
        } else {
            order.push(task.id);
            format!("{} {:?}", task.path, task.title.as_str())
        };
        let node = Node {
            parent: task.parent,
            project: task.project,
            done: task.status.is_done(),
            deleted: task.deleted_at.is_some(),
            who,
        };
        nodes.insert(task.id, node);
    }

    let live = |id: &TaskId| nodes.get(id).filter(|n| !n.deleted);
    let has_live_children: BTreeSet<TaskId> = order
        .iter()
        .filter_map(|id| live(id).and_then(|n| n.parent))
        .collect();
    for id in &order {
        let Some(node) = live(id) else {
            continue;
        };
        if let Some(name) = node.project.and_then(|p| deleted_projects.get(&p)) {
            problems.push(format!(
                "{} would be in the deleted project {:?}",
                node.who,
                name.as_str()
            ));
        }
        if let Some(parent_id) = node.parent {
            match nodes.get(&parent_id) {
                Some(parent) if parent.deleted => {
                    problems.push(format!("{} would be a subtask of a deleted task", node.who));
                }
                Some(parent) => {
                    if has_live_children.contains(id) {
                        problems.push(format!(
                            "{} would be a subtask with subtasks of its own",
                            node.who
                        ));
                    } else if parent.parent.is_none() && parent.project != node.project {
                        problems.push(format!("{} would not be in its parent's project", node.who));
                    }
                    if parent.done && !node.done {
                        problems.push(format!(
                            "{} is done but has an open subtask: {}",
                            parent.who, node.who
                        ));
                    }
                }
                None => {}
            }
        }
    }
    problems
}

/// Writes the plan: projects, then new tasks (top-level ones first, so a
/// subtask's parent exists), then updated tasks. New tasks get short IDs in
/// file order. Tags are created by name as needed.
fn apply(w: &mut Writer<'_>, plan: Plan, now: Timestamp) -> Result<ImportReport> {
    write_projects(w, &plan.projects)?;
    let mut inserts = Vec::new();
    let mut updates = Vec::new();
    for planned in plan.tasks {
        let short_id = match planned.short_id {
            Some(short_id) => short_id,
            None => w.next_short_id()?,
        };
        let task = model_task(planned.task, short_id, &plan.names);
        for tag in &task.tags {
            ensure_tag(w, tag, now)?;
        }
        if planned.short_id.is_some() {
            updates.push(task);
        } else {
            inserts.push(task);
        }
    }
    // A parent before its subtasks (deleted rows may nest deeper than one
    // level); the file check refused loops, so every round inserts some.
    let mut pending = inserts;
    while !pending.is_empty() {
        let waiting: HashSet<TaskId> = pending.iter().map(|task| task.id).collect();
        let (ready, rest): (Vec<Task>, Vec<Task>) = pending
            .into_iter()
            .partition(|task| task.parent.is_none_or(|parent| !waiting.contains(&parent)));
        let stuck = ready.is_empty();
        for task in if stuck { &rest } else { &ready } {
            w.insert_task(task)?;
        }
        pending = if stuck { Vec::new() } else { rest };
    }
    for task in &updates {
        w.update_task(task)?;
    }
    Ok(plan.report)
}

/// A local task as a file task at `path`, to compare or re-save it.
fn file_task(task: &Task, path: &str) -> FileTask {
    FileTask {
        id: task.id,
        title: task.title.clone(),
        notes: task.notes.clone(),
        status: task.status,
        priority: task.priority,
        schedule: task.schedule,
        project: task.project.as_ref().map(|p| p.id),
        parent: task.parent,
        tags: task.tags.clone(),
        created_at: task.created_at,
        updated_at: task.updated_at,
        deleted_at: task.deleted_at,
        path: path.to_string(),
    }
}

/// Writes the projects so that no step breaks the unique live names, even
/// when names swap or move to a row the file deletes: deletions first, then
/// each renamed row under its own ID as a temporary name, then new rows,
/// then the final names.
fn write_projects(w: &mut Writer<'_>, projects: &[(Project, Change)]) -> Result<()> {
    for (project, change) in projects {
        if matches!(change, Change::Update { .. }) && project.is_deleted() {
            w.update_project(project)?;
        }
    }
    for (project, change) in projects {
        if *change == (Change::Update { renamed: true }) && !project.is_deleted() {
            let mut parked = project.clone();
            parked.name = ProjectName::new(&project.id.to_string()).unwrap_or(parked.name);
            w.update_project(&parked)?;
        }
    }
    for (project, change) in projects {
        if *change == Change::Insert {
            w.insert_project(project)?;
        }
    }
    for (project, change) in projects {
        if matches!(change, Change::Update { .. }) && !project.is_deleted() {
            w.update_project(project)?;
        }
    }
    Ok(())
}

/// The model task for a checked file task.
fn model_task(task: FileTask, short_id: ShortId, names: &HashMap<ProjectId, ProjectName>) -> Task {
    Task {
        id: task.id,
        short_id,
        title: task.title,
        notes: task.notes,
        status: task.status,
        priority: task.priority,
        schedule: task.schedule,
        project: task.project.and_then(|id| {
            names.get(&id).map(|name| ProjectRef {
                id,
                name: name.clone(),
            })
        }),
        tags: task.tags,
        parent: task.parent,
        created_at: task.created_at,
        updated_at: task.updated_at,
        deleted_at: task.deleted_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::{
        ExportFile, PriorityName, ProjectRecord, RecurrenceJson, StatusName, TaskRecord,
    };

    const AT: &str = "2026-10-09T10:00:00.123Z";

    /// A valid 26-character ULID ending in `n`.
    fn id(n: u32) -> String {
        format!("01JA{n:0>22}")
    }

    fn project(n: u32, name: &str) -> ProjectRecord {
        ProjectRecord {
            id: id(n),
            name: name.to_string(),
            created_at: AT.to_string(),
            updated_at: AT.to_string(),
            deleted_at: None,
        }
    }

    fn task(n: u32, title: &str) -> TaskRecord {
        TaskRecord {
            id: id(n),
            title: title.to_string(),
            notes: None,
            status: StatusName::Open,
            priority: None,
            due: None,
            project_id: None,
            parent_id: None,
            tags: Vec::new(),
            recurrence: None,
            completed_at: None,
            created_at: AT.to_string(),
            updated_at: AT.to_string(),
            deleted_at: None,
        }
    }

    /// A valid file: project `work` (1); `Parent` (10) in it with tag
    /// `Backend` and subtask `child` (11); `repeat` (12), done, weekly.
    fn sample() -> ExportFile {
        let mut parent = task(10, "Parent");
        parent.project_id = Some(id(1));
        parent.tags = vec!["Backend".to_string()];
        parent.priority = Some(PriorityName::High);
        parent.notes = Some("notes".to_string());
        let mut child = task(11, "child");
        child.parent_id = Some(id(10));
        child.project_id = Some(id(1));
        let mut repeat = task(12, "repeat");
        repeat.due = Some("2026-10-12".to_string());
        repeat.recurrence = Some(RecurrenceJson {
            rule: "1w".to_string(),
            anchor: "2026-10-12".to_string(),
        });
        repeat.status = StatusName::Done;
        repeat.completed_at = Some(AT.to_string());
        ExportFile {
            format: "ferrodo-export".to_string(),
            version: 1,
            exported_at: AT.to_string(),
            projects: vec![project(1, "work")],
            tasks: vec![parent, child, repeat],
        }
    }

    fn problems(file: &ExportFile) -> Vec<String> {
        match check_file(file) {
            Ok(_) => Vec::new(),
            Err(problems) => problems,
        }
    }

    /// The problems after `change` is applied to the sample.
    fn after(change: impl FnOnce(&mut ExportFile)) -> Vec<String> {
        let mut file = sample();
        change(&mut file);
        problems(&file)
    }

    #[test]
    fn a_valid_file_checks() {
        let checked = check_file(&sample()).unwrap();
        assert_eq!(checked.projects.len(), 1);
        assert_eq!(checked.projects[0].0.name.as_str(), "work");
        assert_eq!(checked.projects[0].1, "projects[0]");
        assert_eq!(checked.tasks.len(), 3);
        let parent = &checked.tasks[0];
        assert_eq!(parent.path, "tasks[0]");
        assert_eq!(parent.title.as_str(), "Parent");
        let tags: Vec<&str> = parent.tags.iter().map(TagName::as_str).collect();
        assert_eq!(tags, ["backend"]);
        assert_eq!(parent.priority, Some(Priority::High));
        assert_eq!(parent.project.map(|p| p.to_string()), Some(id(1)));
        assert_eq!(checked.tasks[1].parent.map(|p| p.to_string()), Some(id(10)));
        let repeat = &checked.tasks[2];
        assert!(repeat.status.is_done());
        assert_eq!(
            repeat.schedule.due().map(|d| d.to_string()).as_deref(),
            Some("2026-10-12")
        );
        assert_eq!(
            repeat
                .schedule
                .recurrence()
                .map(|r| r.rule.to_string())
                .as_deref(),
            Some("1w")
        );
    }

    #[test]
    fn bad_ids() {
        assert_eq!(
            after(|f| f.tasks[2].id = "nope".to_string()),
            ["tasks[2].id: \"nope\" is not an ID"]
        );
        assert_eq!(
            after(|f| f.tasks[2].id = id(10)),
            ["tasks[2].id: appears twice (also tasks[0])"]
        );
        assert_eq!(
            after(|f| f.projects.push(project(1, "home"))),
            ["projects[1].id: appears twice (also projects[0])"]
        );
    }

    #[test]
    fn bad_names() {
        assert_eq!(
            after(|f| f.projects[0].name = "bad name!".to_string()),
            ["projects[0].name: \"bad name!\" is not a project name"]
        );
        assert_eq!(
            after(|f| f.projects[0].name = "None".to_string()),
            ["projects[0].name: \"None\" is not a project name"]
        );
        assert_eq!(
            after(|f| f.projects.push(project(2, "Work"))),
            ["projects[1].name: \"Work\" is also the name of projects[0]"]
        );
        // A deleted project may share a live one's name.
        assert_eq!(
            after(|f| {
                let mut old = project(2, "Work");
                old.deleted_at = Some(AT.to_string());
                f.projects.push(old);
            }),
            Vec::<String>::new()
        );
    }

    #[test]
    fn bad_titles_and_tags() {
        assert_eq!(
            after(|f| f.tasks[2].title = "  ".to_string()),
            ["tasks[2].title: a title needs visible text and at most 500 characters"]
        );
        assert_eq!(
            after(|f| f.tasks[2].title = "x".repeat(501)),
            ["tasks[2].title: a title needs visible text and at most 500 characters"]
        );
        assert_eq!(
            after(|f| f.tasks[0].tags = vec!["ok".to_string(), "x y".to_string()]),
            ["tasks[0].tags[1]: \"x y\" is not a tag name"]
        );
    }

    #[test]
    fn bad_dates_and_timestamps() {
        assert_eq!(
            after(|f| f.tasks[0].due = Some("2026-13-01".to_string())),
            ["tasks[0].due: \"2026-13-01\" is not a date (YYYY-MM-DD)"]
        );
        let not_a_timestamp = |path: &str| {
            vec![format!(
                "{path}: \"x\" is not a timestamp (RFC 3339, e.g. 2026-10-06T09:15:02.123Z)"
            )]
        };
        assert_eq!(
            after(|f| f.tasks[1].created_at = "x".to_string()),
            not_a_timestamp("tasks[1].created_at")
        );
        assert_eq!(
            after(|f| f.projects[0].updated_at = "x".to_string()),
            not_a_timestamp("projects[0].updated_at")
        );
        assert_eq!(
            after(|f| f.exported_at = "x".to_string()),
            not_a_timestamp("exported_at")
        );
        assert_eq!(
            after(|f| f.tasks[1].deleted_at = Some("x".to_string())),
            not_a_timestamp("tasks[1].deleted_at")
        );
    }

    #[test]
    fn unstorable_years_are_refused() {
        let outside = |path: &str, text: &str| {
            vec![format!(
                "{path}: {text:?} is outside the years 0000 to 9999"
            )]
        };
        assert_eq!(
            after(|f| f.tasks[0].created_at = "-000001-06-01T00:00:00Z".to_string()),
            outside("tasks[0].created_at", "-000001-06-01T00:00:00Z")
        );
        assert_eq!(
            after(|f| f.tasks[0].due = Some("-000001-06-01".to_string())),
            outside("tasks[0].due", "-000001-06-01")
        );
        assert_eq!(
            after(|f| f.tasks[2].recurrence.as_mut().unwrap().anchor = "-000001-06-01".to_string()),
            outside("tasks[2].recurrence.anchor", "-000001-06-01")
        );
    }

    #[test]
    fn year_range_edges() {
        let mut file = sample();
        file.tasks[0].created_at = "0000-01-01T00:00:00Z".to_string();
        // jiff's timestamps end at 9999-12-30T22:00Z (so every time zone
        // still has a date); later ones are "not a timestamp".
        file.tasks[1].updated_at = "9999-12-30T21:59:59.999Z".to_string();
        file.tasks[2].due = Some("9999-12-31".to_string());
        file.tasks[2].recurrence = None;
        file.tasks[0].due = Some("0000-01-01".to_string());
        let (_b, mut b) = service();
        b.import(&file, ImportMode::Merge, "edges.json").unwrap();
        // Everything reads back.
        assert_eq!(b.export(false).unwrap().tasks.len(), 3);
        assert!(b.view(&crate::service::View::All, "").is_ok());
    }

    #[test]
    fn timestamps_are_normalized() {
        let mut file = sample();
        file.tasks[0].updated_at = "2026-10-06T11:15:02.1234+02:00".to_string();
        let checked = check_file(&file).unwrap();
        assert_eq!(
            crate::model::timestamp_text(checked.tasks[0].updated_at),
            "2026-10-06T09:15:02.123Z"
        );
    }

    #[test]
    fn done_needs_completed_at() {
        assert_eq!(
            after(|f| f.tasks[2].completed_at = None),
            ["tasks[2].completed_at: a done task needs completed_at"]
        );
        assert_eq!(
            after(|f| f.tasks[0].completed_at = Some(AT.to_string())),
            ["tasks[0].completed_at: an open task has no completed_at"]
        );
    }

    #[test]
    fn bad_recurrence() {
        assert_eq!(
            after(|f| f.tasks[2].recurrence.as_mut().unwrap().rule = "fortnightly".to_string()),
            ["tasks[2].recurrence.rule: \"fortnightly\" is not a repeat rule"]
        );
        assert_eq!(
            after(|f| f.tasks[2].recurrence.as_mut().unwrap().anchor = "soon".to_string()),
            ["tasks[2].recurrence.anchor: \"soon\" is not a date (YYYY-MM-DD)"]
        );
        assert_eq!(
            after(|f| f.tasks[2].due = None),
            ["tasks[2].recurrence: a repeating task needs a due date"]
        );
        assert_eq!(
            after(|f| {
                f.tasks[1].due = Some("2026-10-12".to_string());
                f.tasks[1].recurrence = f.tasks[2].recurrence.clone();
            }),
            ["tasks[1].recurrence: subtasks cannot repeat"]
        );
    }

    #[test]
    fn dangling_references() {
        assert_eq!(
            after(|f| f.tasks[2].project_id = Some(id(9))),
            [format!(
                "tasks[2].project_id: no project \"{}\" in the file",
                id(9)
            )]
        );
        assert_eq!(
            after(|f| f.tasks[1].parent_id = Some(id(99))),
            [format!(
                "tasks[1].parent_id: no task \"{}\" in the file",
                id(99)
            )]
        );
    }

    #[test]
    fn a_dangling_parent_is_reported_with_other_problems() {
        assert_eq!(
            after(|f| f.tasks[2].parent_id = Some(id(99))),
            [
                "tasks[2].recurrence: subtasks cannot repeat".to_string(),
                format!("tasks[2].parent_id: no task \"{}\" in the file", id(99)),
            ]
        );
    }

    #[test]
    fn subtask_rules() {
        // A subtask of a subtask.
        let mut file = sample();
        let mut grandchild = task(13, "grandchild");
        grandchild.parent_id = Some(id(11));
        grandchild.project_id = Some(id(1));
        file.tasks.push(grandchild);
        assert_eq!(
            problems(&file),
            ["tasks[3].parent_id: tasks[1] is itself a subtask"]
        );
        // Its own parent.
        assert_eq!(
            after(|f| {
                f.tasks[2].parent_id = Some(id(12));
                f.tasks[2].recurrence = None;
            }),
            ["tasks[2].parent_id: tasks[2] is itself a subtask"]
        );
        // Another project than its parent.
        assert_eq!(
            after(|f| f.tasks[1].project_id = None),
            ["tasks[1].project_id: a subtask must be in its parent's project (tasks[0])"]
        );
        // A done parent with an open live subtask; a deleted one doesn't count.
        let done = |f: &mut ExportFile| {
            f.tasks[0].status = StatusName::Done;
            f.tasks[0].completed_at = Some(AT.to_string());
        };
        assert_eq!(
            after(done),
            ["tasks[0].status: a done task has an open subtask (tasks[1])"]
        );
        assert_eq!(
            after(|f| {
                done(f);
                f.tasks[1].deleted_at = Some(AT.to_string());
            }),
            Vec::<String>::new()
        );
    }

    // ---- merging --------------------------------------------------------

    use crate::model::ShortId;
    use crate::service::test_support::{add, add_under, by_short_id, project_named, service};
    use crate::service::{AddOptions, ImportMode, ImportReport, TaskService};

    const LATER: &str = "2026-10-09T11:00:00.000Z";
    const EARLIER: &str = "2026-10-09T09:00:00.000Z";

    fn import(s: &mut TaskService, file: &ExportFile) -> crate::Result<ImportReport> {
        s.import(file, ImportMode::Merge, "backup.json")
    }

    fn report(added: usize, updated: usize, unchanged: usize) -> ImportReport {
        ImportReport {
            added,
            updated,
            unchanged,
            deleted: 0,
        }
    }

    /// A list with a project, tags, notes, a subtask, a repeating task and
    /// a done task (5 tasks).
    fn source() -> (tempfile::TempDir, TaskService) {
        let (tmp, mut s) = service();
        let options = AddOptions {
            notes: Some("line one\nline two".to_string()),
            ..AddOptions::default()
        };
        s.add("Parent @Work +backend +api p:h due:2026-10-20", options)
            .unwrap();
        add_under(&mut s, "child due:2026-10-19", 1).unwrap();
        add(&mut s, "repeat every:2w due:2026-10-12");
        add(&mut s, "finished p:l");
        s.complete(&[ShortId::new(4).unwrap()], false).unwrap();
        add(&mut s, "plain");
        (tmp, s)
    }

    fn task_titles(s: &mut TaskService) -> Vec<String> {
        let mut titles: Vec<String> = s
            .export(true)
            .unwrap()
            .tasks
            .iter()
            .map(|t| t.title.clone())
            .collect();
        titles.sort_unstable();
        titles
    }

    #[test]
    fn import_into_an_empty_list() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        assert_eq!(import(&mut b, &file).unwrap(), report(5, 0, 0));
        assert_eq!(b.export(false).unwrap().tasks, file.tasks);
        assert_eq!(b.export(false).unwrap().projects, file.projects);
        // New short IDs, in file order.
        for (n, record) in file.tasks.iter().enumerate() {
            let task = by_short_id(&mut b, n as u64 + 1).unwrap();
            assert_eq!(task.id.to_string(), record.id);
        }
    }

    #[test]
    fn round_trip_is_exact() {
        for include_deleted in [false, true] {
            let (_a, mut a) = source();
            a.delete(&[ShortId::new(5).unwrap()], false).unwrap();
            let file = a.export(include_deleted).unwrap();
            let (_b, mut b) = service();
            import(&mut b, &file).unwrap();
            assert_eq!(
                b.export(include_deleted).unwrap(),
                file,
                "{include_deleted}"
            );
        }
    }

    #[test]
    fn newer_rows_win() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        import(&mut b, &file).unwrap();
        let mut edited = file.clone();
        edited.tasks[4].title = "renamed".to_string();
        edited.tasks[4].updated_at = LATER.to_string();
        edited.tasks[3].title = "stale".to_string();
        edited.tasks[3].updated_at = EARLIER.to_string();
        // Same time: the local row stays.
        edited.tasks[2].title = "tie".to_string();
        assert_eq!(import(&mut b, &edited).unwrap(), report(0, 1, 4));
        let titles = task_titles(&mut b);
        assert!(titles.contains(&"renamed".to_string()), "{titles:?}");
        assert!(!titles.contains(&"stale".to_string()), "{titles:?}");
        assert!(!titles.contains(&"tie".to_string()), "{titles:?}");
        // The updated task kept its short ID.
        assert_eq!(by_short_id(&mut b, 5).unwrap().title.as_str(), "renamed");
    }

    #[test]
    fn newer_tombstone_deletes() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        import(&mut b, &file).unwrap();
        let mut edited = file.clone();
        // A task with no subtasks: deleting a parent would leave its live
        // subtask under a deleted task, which the merge refuses.
        let plain = edited
            .tasks
            .iter_mut()
            .find(|t| t.title == "plain")
            .unwrap();
        plain.deleted_at = Some(LATER.to_string());
        plain.updated_at = LATER.to_string();
        assert_eq!(import(&mut b, &edited).unwrap(), report(0, 1, 4));
        let live = b.export(false).unwrap();
        assert!(live.tasks.iter().all(|t| t.title != "plain"));
    }

    #[test]
    fn project_matched_by_name() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        add(&mut b, "mine @work");
        let work = project_named(&mut b, "work").unwrap();
        assert_ne!(work.id.to_string(), file.projects[0].id);
        assert_eq!(import(&mut b, &file).unwrap(), report(5, 0, 0));
        let exported = b.export(false).unwrap();
        assert_eq!(exported.projects.len(), 1, "{:?}", exported.projects);
        assert_eq!(exported.projects[0].id, work.id.to_string());
        let parent = exported.tasks.iter().find(|t| t.title == "Parent").unwrap();
        assert_eq!(parent.project_id, Some(work.id.to_string()));
    }

    #[test]
    fn importing_twice_changes_nothing() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        import(&mut b, &file).unwrap();
        let before = b.export(true).unwrap();
        assert_eq!(import(&mut b, &file).unwrap(), report(0, 0, 5));
        assert_eq!(b.export(true).unwrap(), before);
    }

    #[test]
    fn result_check_stops_everything() {
        let (_b, mut b) = service();
        add(&mut b, "A");
        add_under(&mut b, "C", 1).unwrap();
        add(&mut b, "B");
        let mut file = b.export(false).unwrap();
        // The file makes A a subtask of B; here A has a subtask.
        let b_id = file
            .tasks
            .iter()
            .find(|t| t.title == "B")
            .unwrap()
            .id
            .clone();
        file.tasks.retain(|t| t.title != "C");
        let a_record = file.tasks.iter_mut().find(|t| t.title == "A").unwrap();
        a_record.parent_id = Some(b_id);
        a_record.updated_at = LATER.to_string();
        let err = import(&mut b, &file).unwrap_err();
        assert_eq!(
            err.report(),
            "error: backup.json: task 1 \"A\" would be a subtask with subtasks of its own\n\
             hint: nothing was imported"
        );
        assert!(by_short_id(&mut b, 1).unwrap().parent.is_none());
        assert_eq!(b.undo().unwrap().as_deref(), Some("add 3"));
    }

    #[test]
    fn project_name_collision() {
        let (_b, mut b) = service();
        add(&mut b, "x @work");
        add(&mut b, "y @home");
        let mut file = b.export(false).unwrap();
        // Only "home" is in the file, renamed to the other project's name.
        file.projects.retain(|p| p.name == "home");
        file.tasks.retain(|t| t.title == "y");
        let home = file.projects.iter_mut().find(|p| p.name == "home").unwrap();
        home.name = "Work".to_string();
        home.updated_at = LATER.to_string();
        let err = import(&mut b, &file).unwrap_err();
        assert_eq!(
            err.to_string(),
            "backup.json: two live projects would be named \"Work\""
        );
        assert!(project_named(&mut b, "home").is_some());
    }

    #[test]
    fn one_undo_reverses_an_import() {
        let (_a, mut a) = source();
        let mut file = a.export(false).unwrap();
        let (_b, mut b) = service();
        add(&mut b, "mine");
        import(&mut b, &file).unwrap();
        // An update too: the second import renames "plain".
        let plain = file.tasks.iter_mut().find(|t| t.title == "plain").unwrap();
        plain.title = "renamed".to_string();
        plain.updated_at = LATER.to_string();
        import(&mut b, &file).unwrap();
        assert_eq!(b.undo().unwrap().as_deref(), Some("import backup.json"));
        assert!(task_titles(&mut b).contains(&"plain".to_string()));
        assert_eq!(b.undo().unwrap().as_deref(), Some("import backup.json"));
        assert_eq!(task_titles(&mut b), ["mine"]);
        assert!(project_named(&mut b, "work").is_none());
    }

    fn sid(n: u64) -> ShortId {
        ShortId::new(n).unwrap()
    }

    /// Backups with deleted subtasks that the subtask rules no longer
    /// cover (they don't follow their parent) restore exactly.
    #[test]
    fn deleted_subtasks_round_trip() {
        use crate::parse::Change;
        use crate::service::EditOptions;
        // A deleted subtask left in its parent's old project.
        let (_a, mut a) = service();
        add(&mut a, "Parent @work");
        add_under(&mut a, "Child", 1).unwrap();
        a.delete(&[sid(2)], false).unwrap();
        a.edit(sid(1), "@home", EditOptions::default()).unwrap();
        // A deleted subtask under a task that became a subtask itself.
        add(&mut a, "A");
        add_under(&mut a, "C", 3).unwrap();
        a.delete(&[sid(4)], false).unwrap();
        add(&mut a, "B");
        let options = EditOptions {
            parent: Change::Set(sid(5)),
            ..EditOptions::default()
        };
        a.edit(sid(3), "", options).unwrap();
        let file = a.export(true).unwrap();
        let (_b, mut b) = service();
        assert_eq!(import(&mut b, &file).unwrap().added, 5);
        assert_eq!(b.export(true).unwrap(), file);
    }

    #[test]
    fn parent_loops_are_refused() {
        let mut file = sample();
        file.tasks[0].parent_id = Some(id(11));
        file.tasks[0].deleted_at = Some(AT.to_string());
        file.tasks[1].deleted_at = Some(AT.to_string());
        let found = problems(&file);
        assert!(
            found.contains(&"tasks[0].parent_id: its parents loop back to it".to_string()),
            "{found:?}"
        );
    }

    #[test]
    fn project_renames_never_clash() {
        let (_b, mut b) = service();
        add(&mut b, "x @alpha");
        add(&mut b, "y @beta");
        add(&mut b, "z @gamma");
        let mut file = b.export(true).unwrap();
        let named = |file: &mut ExportFile, from: &str, to: &str| {
            let p = file.projects.iter_mut().find(|p| p.name == from).unwrap();
            p.name = to.to_string();
            p.updated_at = LATER.to_string();
        };
        // Swap two names.
        named(&mut file, "alpha", "beta-new");
        named(&mut file, "beta", "alpha");
        named(&mut file, "beta-new", "beta");
        // Delete gamma and give its name to... nobody yet: a later rename.
        let gamma = file
            .projects
            .iter_mut()
            .find(|p| p.name == "gamma")
            .unwrap();
        gamma.deleted_at = Some(LATER.to_string());
        gamma.updated_at = LATER.to_string();
        let z = file.tasks.iter_mut().find(|t| t.title == "z").unwrap();
        z.deleted_at = Some(LATER.to_string());
        z.updated_at = LATER.to_string();
        named(&mut file, "alpha", "gamma");
        for mode in [ImportMode::Merge, ImportMode::Replace] {
            let (_c, mut c) = service();
            import(&mut c, &b.export(true).unwrap()).unwrap();
            c.import(&file, mode, "backup.json").unwrap();
            assert!(project_named(&mut c, "beta").is_some(), "{mode:?}");
            assert!(project_named(&mut c, "gamma").is_some(), "{mode:?}");
            assert!(project_named(&mut c, "alpha").is_none(), "{mode:?}");
        }
    }

    #[test]
    fn id_matches_come_before_name_matches() {
        let (_b, mut b) = service();
        add(&mut b, "x @work");
        let work = project_named(&mut b, "work").unwrap();
        let mut file = b.export(false).unwrap();
        // The file renamed this project to "office" and made a new "Work",
        // listed first.
        file.projects[0].name = "office".to_string();
        file.projects[0].updated_at = LATER.to_string();
        let mut new_work = project(77, "Work");
        new_work.created_at = EARLIER.to_string();
        file.projects.insert(0, new_work);
        let mut y = task(78, "y");
        y.project_id = Some(id(77));
        file.tasks.push(y);
        import(&mut b, &file).unwrap();
        let office = project_named(&mut b, "office").unwrap();
        assert_eq!(office.id, work.id);
        let new = project_named(&mut b, "Work").unwrap();
        assert_eq!(new.id.to_string(), id(77));
        let y = by_short_id(&mut b, 2).unwrap();
        assert_eq!(y.project.unwrap().id, new.id);
    }

    // ---- replacing ------------------------------------------------------

    fn replace(s: &mut TaskService, file: &ExportFile) -> crate::Result<ImportReport> {
        s.import(file, ImportMode::Replace, "backup.json")
    }

    fn live_titles(s: &mut TaskService) -> Vec<String> {
        let mut titles: Vec<String> = s
            .export(false)
            .unwrap()
            .tasks
            .iter()
            .map(|t| t.title.clone())
            .collect();
        titles.sort_unstable();
        titles
    }

    #[test]
    fn replace_makes_the_list_the_file() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        import(&mut b, &file).unwrap();
        add(&mut b, "extra @side");
        // A local edit newer than the file: replace overwrites it anyway.
        let mut plain = by_short_id(&mut b, 5).unwrap();
        let original = plain.title.as_str().to_string();
        plain.title = crate::model::Title::new("edited here").unwrap();
        plain.updated_at = crate::service::test_support::ts(LATER);
        crate::service::test_support::save(&mut b, &plain);
        assert_eq!(
            replace(&mut b, &file).unwrap(),
            ImportReport {
                added: 0,
                updated: 1,
                unchanged: 4,
                deleted: 1,
            }
        );
        let mut expected: Vec<String> = file.tasks.iter().map(|t| t.title.clone()).collect();
        expected.sort_unstable();
        assert_eq!(live_titles(&mut b), expected);
        assert_eq!(by_short_id(&mut b, 5).unwrap().title.as_str(), original);
        assert!(project_named(&mut b, "side").is_none());
        let deleted = b.export(true).unwrap();
        let extra = deleted.tasks.iter().find(|t| t.title == "extra").unwrap();
        assert_eq!(extra.deleted_at.as_deref(), Some(AT));
        assert_eq!(extra.updated_at, AT);
    }

    #[test]
    fn replace_keeps_matching_rows_unchanged() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        import(&mut b, &file).unwrap();
        let before = b.export(true).unwrap();
        assert_eq!(
            replace(&mut b, &file).unwrap(),
            ImportReport {
                added: 0,
                updated: 0,
                unchanged: 5,
                deleted: 0,
            }
        );
        assert_eq!(b.export(true).unwrap(), before);
    }

    #[test]
    fn undo_after_replace() {
        let (_a, mut a) = source();
        let file = a.export(false).unwrap();
        let (_b, mut b) = service();
        add(&mut b, "mine1 @home");
        add(&mut b, "mine2");
        let report = replace(&mut b, &file).unwrap();
        assert_eq!((report.added, report.deleted), (5, 2));
        assert!(project_named(&mut b, "home").is_none());
        assert_eq!(b.undo().unwrap().as_deref(), Some("import backup.json"));
        assert_eq!(live_titles(&mut b), ["mine1", "mine2"]);
        assert!(project_named(&mut b, "home").is_some());
        // Short IDs are never reused: the imported ones (3..=7) stay taken.
        assert_eq!(add(&mut b, "new").short_id.get(), 8);
    }

    #[test]
    fn every_problem_in_file_order() {
        let found = after(|f| {
            f.tasks[2].title = String::new();
            f.projects[0].name = "!".to_string();
            f.tasks[0].due = Some("x".to_string());
        });
        assert_eq!(
            found,
            [
                "projects[0].name: \"!\" is not a project name",
                "tasks[0].due: \"x\" is not a date (YYYY-MM-DD)",
                "tasks[2].title: a title needs visible text and at most 500 characters",
            ]
        );
    }
}
