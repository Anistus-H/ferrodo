//! `fdo import`: an export file checked, then merged into the list or
//! replacing it.

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use jiff::civil::Date;

use crate::clock::truncate_to_millis;
use crate::exchange::{
    ExportFile, PriorityName, ProjectRecord, RecurrenceJson, StatusName, TaskRecord,
};
use crate::model::{
    Priority, Project, ProjectId, ProjectName, RecurRule, Recurrence, Schedule, Status, TagName,
    TaskId, Title,
};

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
        text.parse::<Timestamp>()
            .map(truncate_to_millis)
            .map_err(|_| {
                self.report(
                    row,
                    format!(
                        "{path}: {text:?} is not a timestamp (RFC 3339, e.g. 2026-10-06T09:15:02.123Z)"
                    ),
                )
            })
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
        text.parse::<Date>()
            .map_err(|_| self.report(row, format!("{path}: {text:?} is not a date (YYYY-MM-DD)")))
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

    /// Parents are top-level, a subtask shares its parent's project, and a
    /// done live task has no open live subtask. Runs once every row is valid,
    /// so `tasks` holds every row at its file index.
    fn relations(&mut self, tasks: &[FileTask]) {
        for (i, task) in tasks.iter().enumerate() {
            let Some(parent_id) = task.parent else {
                continue;
            };
            let Some(&j) = self.task_rows.get(&parent_id.to_string()) else {
                continue;
            };
            let parent = &tasks[j];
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
            let live = task.deleted_at.is_none() && parent.deleted_at.is_none();
            if live && parent.status.is_done() && !task.status.is_done() {
                self.report(
                    Row::Task(j),
                    format!("tasks[{j}].status: a done task has an open subtask (tasks[{i}])"),
                );
            }
        }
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
