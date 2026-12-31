//! The public JSON shapes: `--json` output, and the `fdo export` file.
//!
//! These structs mirror the documented shape field for field (declaration
//! order is key order), so the internal model can change without changing
//! what scripts read. Breaking changes here need a major version bump.
//! They are built from model types only.

use serde::{Deserialize, Serialize};

use crate::model::{Priority, Project, ProjectRef, TagName, Task, timestamp_text};

/// A task as printed by `list --json` and `show --json`: the export task
/// fields plus `short_id`, the project's name, `context` and `subtasks`.
/// Every key is always present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskJson {
    /// The number people type to refer to the task.
    pub short_id: u64,
    /// The task's ULID.
    pub id: String,
    /// The title.
    pub title: String,
    /// The notes, as stored.
    pub notes: Option<String>,
    /// `"open"` or `"done"`.
    pub status: &'static str,
    /// `"high"`, `"med"`, `"low"`, or `null`.
    pub priority: Option<&'static str>,
    /// `YYYY-MM-DD`.
    pub due: Option<String>,
    /// The project's ULID.
    pub project_id: Option<String>,
    /// The project's name.
    pub project: Option<String>,
    /// The parent task's ULID, for a subtask.
    pub parent_id: Option<String>,
    /// Tag names, sorted, without `+`.
    pub tags: Vec<String>,
    /// How the task repeats.
    pub recurrence: Option<RecurrenceJson>,
    /// When the task was done.
    pub completed_at: Option<String>,
    /// When the task was created.
    pub created_at: String,
    /// When the task last changed.
    pub updated_at: String,
    /// When the task was deleted.
    pub deleted_at: Option<String>,
    /// Listed only because some of its subtasks match.
    pub context: bool,
    /// Its subtasks (always empty for a subtask).
    pub subtasks: Vec<TaskJson>,
}

/// A task's recurrence: `{"rule": "1w", "anchor": "2026-09-29"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecurrenceJson {
    /// The rule as typed after `every:`, normalized (`1d`, `2w`, `weekday`,
    /// `mon,thu`).
    pub rule: String,
    /// The date the series is computed from, `YYYY-MM-DD`.
    pub anchor: String,
}

impl RecurrenceJson {
    fn new(recurrence: crate::model::Recurrence) -> Self {
        Self {
            rule: recurrence.rule.to_string(),
            anchor: recurrence.anchor.to_string(),
        }
    }
}

/// What an export file says in `"format"`.
pub const EXPORT_FORMAT: &str = "ferrodo-export";

/// The export file version this `fdo` writes and reads.
pub const EXPORT_VERSION: u32 = 1;

/// A whole `fdo export` file. Read back by `fdo import`; a key it doesn't
/// know is an error, so a typo in a hand-edited file isn't dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportFile {
    /// Always [`EXPORT_FORMAT`].
    pub format: String,
    /// [`EXPORT_VERSION`] when written by this `fdo`.
    pub version: u32,
    /// When the file was written.
    pub exported_at: String,
    /// The projects, including any project an exported task points at.
    pub projects: Vec<ProjectRecord>,
    /// The tasks; tags travel inside them, by name.
    pub tasks: Vec<TaskRecord>,
}

/// Reads an export file from `text`, checking its shape, `format` and
/// `version` (the meaning of its values is checked by the import).
///
/// # Errors
///
/// The first problem as `<path>: <message>` (path `.` for the whole file,
/// `tasks[3].due` for a field), with the hint to show: `nothing was
/// imported`, or `upgrade fdo` for a newer version.
pub fn read_export(text: &str) -> Result<ExportFile, (String, &'static str)> {
    const HINT: &str = "nothing was imported";
    // Some editors start a UTF-8 file with a byte-order mark.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    // Anything but an object (a list, a `--json` listing) isn't an export;
    // say so instead of serde's view of the first mismatch.
    let not_an_object =
        serde_json::from_str::<serde_json::Value>(text).is_ok_and(|value| !value.is_object());
    if not_an_object {
        return Err((
            ".: not a ferrodo export (expected an object with \"format\": \"ferrodo-export\")"
                .to_string(),
            HINT,
        ));
    }
    let mut json = serde_json::Deserializer::from_str(text);
    let file: ExportFile = serde_path_to_error::deserialize(&mut json)
        .map_err(|err| (format!("{}: {}", err.path(), err.inner()), HINT))?;
    json.end().map_err(|err| (format!(".: {err}"), HINT))?;
    if file.format != EXPORT_FORMAT {
        return Err((
            format!("format: {:?} is not a ferrodo export", file.format),
            HINT,
        ));
    }
    match file.version {
        EXPORT_VERSION => Ok(file),
        0 => Err(("version: unknown export version 0".to_string(), HINT)),
        newer => Err((
            format!(
                "version: export version {newer} is newer than this fdo reads ({EXPORT_VERSION})"
            ),
            "upgrade fdo",
        )),
    }
}

/// A project in an export file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRecord {
    /// The project's ULID.
    pub id: String,
    /// The project's name.
    pub name: String,
    /// When the project was created.
    pub created_at: String,
    /// When the project last changed.
    pub updated_at: String,
    /// When the project was deleted.
    pub deleted_at: Option<String>,
}

impl ProjectRecord {
    /// `project` as written in an export.
    #[must_use]
    pub fn from_project(project: &Project) -> Self {
        Self {
            id: project.id.to_string(),
            name: project.name.as_str().to_string(),
            created_at: timestamp_text(project.created_at),
            updated_at: timestamp_text(project.updated_at),
            deleted_at: project.deleted_at.map(timestamp_text),
        }
    }
}

/// A task in an export file: the `--json` task without the short ID, the
/// project's name, `context` and `subtasks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRecord {
    /// The task's ULID.
    pub id: String,
    /// The title.
    pub title: String,
    /// The notes, as stored.
    pub notes: Option<String>,
    /// `"open"` or `"done"`.
    pub status: StatusName,
    /// `"high"`, `"med"`, `"low"`, or `null`.
    pub priority: Option<PriorityName>,
    /// `YYYY-MM-DD`.
    pub due: Option<String>,
    /// The project's ULID.
    pub project_id: Option<String>,
    /// The parent task's ULID, for a subtask.
    pub parent_id: Option<String>,
    /// Tag names, sorted, without `+`.
    #[serde(default)]
    pub tags: Vec<String>,
    /// How the task repeats.
    pub recurrence: Option<RecurrenceJson>,
    /// When the task was done.
    pub completed_at: Option<String>,
    /// When the task was created.
    pub created_at: String,
    /// When the task last changed.
    pub updated_at: String,
    /// When the task was deleted.
    pub deleted_at: Option<String>,
}

impl TaskRecord {
    /// `task` as written in an export.
    #[must_use]
    pub fn from_task(task: &Task) -> Self {
        Self {
            id: task.id.to_string(),
            title: task.title.as_str().to_string(),
            notes: task.notes.clone(),
            status: if task.status.is_done() {
                StatusName::Done
            } else {
                StatusName::Open
            },
            priority: task.priority.map(|priority| match priority {
                Priority::High => PriorityName::High,
                Priority::Med => PriorityName::Med,
                Priority::Low => PriorityName::Low,
            }),
            due: task.schedule.due().map(|due| due.to_string()),
            project_id: task.project.as_ref().map(|p| p.id.to_string()),
            parent_id: task.parent.map(|id| id.to_string()),
            tags: task.tags.iter().map(|t| t.as_str().to_string()).collect(),
            recurrence: task.schedule.recurrence().map(|r| RecurrenceJson::new(*r)),
            completed_at: task.status.completed_at().map(timestamp_text),
            created_at: timestamp_text(task.created_at),
            updated_at: timestamp_text(task.updated_at),
            deleted_at: task.deleted_at.map(timestamp_text),
        }
    }
}

/// A task's status in an export file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusName {
    Open,
    Done,
}

/// A task's priority in an export file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PriorityName {
    High,
    Med,
    Low,
}

impl TaskJson {
    /// `task` with `subtasks` nested under it; `context` marks a task listed
    /// only because of its subtasks.
    #[must_use]
    pub fn new(task: &Task, context: bool, subtasks: &[Task]) -> Self {
        Self {
            short_id: task.short_id.get(),
            id: task.id.to_string(),
            title: task.title.as_str().to_string(),
            notes: task.notes.clone(),
            status: if task.status.is_done() {
                "done"
            } else {
                "open"
            },
            priority: task.priority.map(|priority| match priority {
                Priority::High => "high",
                Priority::Med => "med",
                Priority::Low => "low",
            }),
            due: task.schedule.due().map(|due| due.to_string()),
            project_id: task.project.as_ref().map(|p| p.id.to_string()),
            project: task.project.as_ref().map(|p| p.name.as_str().to_string()),
            parent_id: task.parent.map(|id| id.to_string()),
            tags: task.tags.iter().map(|t| t.as_str().to_string()).collect(),
            recurrence: task.schedule.recurrence().map(|r| RecurrenceJson::new(*r)),
            completed_at: task.status.completed_at().map(timestamp_text),
            created_at: timestamp_text(task.created_at),
            updated_at: timestamp_text(task.updated_at),
            deleted_at: task.deleted_at.map(timestamp_text),
            context,
            subtasks: subtasks
                .iter()
                .map(|sub| Self::new(sub, false, &[]))
                .collect(),
        }
    }
}

/// A project as printed by `projects --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectJson {
    /// The project's ULID.
    pub id: String,
    /// The project's name.
    pub name: String,
    /// How many open tasks its view lists.
    pub open_tasks: usize,
}

impl ProjectJson {
    /// `project` with its count of open tasks.
    #[must_use]
    pub fn new(project: &ProjectRef, open_tasks: usize) -> Self {
        Self {
            id: project.id.to_string(),
            name: project.name.as_str().to_string(),
            open_tasks,
        }
    }
}

/// A tag as printed by `tags --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagJson {
    /// The tag's name, without `+`.
    pub name: String,
    /// How many open tasks its view lists.
    pub open_tasks: usize,
}

impl TagJson {
    /// `tag` with its count of open tasks.
    #[must_use]
    pub fn new(tag: &TagName, open_tasks: usize) -> Self {
        Self {
            name: tag.as_str().to_string(),
            open_tasks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ShortId;
    use crate::service::test_support::*;
    use crate::service::{AddOptions, TaskService};

    fn added(service: &mut TaskService, input: &str, notes: Option<&str>) -> Task {
        let options = AddOptions {
            notes: notes.map(str::to_string),
            ..AddOptions::default()
        };
        service.add(input, options).unwrap()
    }

    #[test]
    fn fields_as_documented() {
        let (_tmp, mut s) = service();
        let task = added(
            &mut s,
            "Fix login bug @work +backend +api p:h due:2026-10-04",
            Some("Repro on staging"),
        );
        let work = project_named(&mut s, "work").unwrap();
        let json = TaskJson::new(&task, false, &[]);
        assert_eq!(json.short_id, 1);
        assert_eq!(json.id, task.id.to_string());
        assert_eq!(json.title, "Fix login bug");
        assert_eq!(json.notes.as_deref(), Some("Repro on staging"));
        assert_eq!(json.status, "open");
        assert_eq!(json.priority, Some("high"));
        assert_eq!(json.due.as_deref(), Some("2026-10-04"));
        assert_eq!(json.project_id, Some(work.id.to_string()));
        assert_eq!(json.project.as_deref(), Some("work"));
        assert_eq!(json.parent_id, None);
        assert_eq!(json.tags, ["api", "backend"]);
        assert_eq!(json.recurrence, None);
        assert_eq!(json.completed_at, None);
        assert_eq!(json.created_at, "2026-10-09T10:00:00.123Z");
        assert_eq!(json.updated_at, "2026-10-09T10:00:00.123Z");
        assert_eq!(json.deleted_at, None);
        assert!(!json.context);
        assert_eq!(json.subtasks, []);
    }

    #[test]
    fn a_task_without_project_or_tags() {
        let (_tmp, mut s) = service();
        let task = add(&mut s, "Buy milk");
        let json = TaskJson::new(&task, false, &[]);
        assert_eq!(json.notes, None);
        assert_eq!(json.priority, None);
        assert_eq!(json.due, None);
        assert_eq!(json.project_id, None);
        assert_eq!(json.project, None);
        assert_eq!(json.tags, Vec::<String>::new());
    }

    #[test]
    fn priorities_statuses_and_recurrences() {
        let (_tmp, mut s) = service();
        let med = add(&mut s, "a p:m");
        let low = add(&mut s, "b p:l");
        assert_eq!(TaskJson::new(&med, false, &[]).priority, Some("med"));
        assert_eq!(TaskJson::new(&low, false, &[]).priority, Some("low"));

        s.complete(&[ShortId::new(2).unwrap()], false).unwrap();
        let done = by_short_id(&mut s, 2).unwrap();
        let json = TaskJson::new(&done, false, &[]);
        assert_eq!(json.status, "done");
        assert_eq!(
            json.completed_at.as_deref(),
            Some("2026-10-09T10:00:00.123Z")
        );

        for (rule, text) in [
            ("day", "1d"),
            ("2w", "2w"),
            ("weekday", "weekday"),
            ("mon,thu", "mon,thu"),
        ] {
            let task = add(&mut s, &format!("r every:{rule} due:today"));
            assert_eq!(
                TaskJson::new(&task, false, &[]).recurrence,
                Some(RecurrenceJson {
                    rule: text.to_string(),
                    anchor: "2026-10-09".to_string(),
                }),
                "{rule}"
            );
        }
    }

    #[test]
    fn subtasks_are_nested_with_every_key() {
        let (_tmp, mut s) = service();
        let parent = add(&mut s, "Plan trip @home");
        let sub = add_under(&mut s, "book flights due:2026-10-20", 1).unwrap();
        let json = TaskJson::new(&parent, true, std::slice::from_ref(&sub));
        assert!(json.context);
        assert_eq!(json.subtasks.len(), 1);
        let child = &json.subtasks[0];
        assert_eq!(child.parent_id, Some(parent.id.to_string()));
        assert!(!child.context);
        assert_eq!(child.subtasks, []);
        let value = serde_json::to_value(child).unwrap();
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut expected = KEYS.to_vec();
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }

    /// The documented key order of a task object.
    const KEYS: [&str; 18] = [
        "short_id",
        "id",
        "title",
        "notes",
        "status",
        "priority",
        "due",
        "project_id",
        "project",
        "parent_id",
        "tags",
        "recurrence",
        "completed_at",
        "created_at",
        "updated_at",
        "deleted_at",
        "context",
        "subtasks",
    ];

    /// The documented key order of an export task.
    const RECORD_KEYS: [&str; 14] = [
        "id",
        "title",
        "notes",
        "status",
        "priority",
        "due",
        "project_id",
        "parent_id",
        "tags",
        "recurrence",
        "completed_at",
        "created_at",
        "updated_at",
        "deleted_at",
    ];

    #[test]
    fn task_record_keys_in_order() {
        let (_tmp, mut s) = service();
        let parent = add(&mut s, "Plan trip");
        let mut task = added(
            &mut s,
            "Fix login @work +backend +api p:h every:week due:2026-10-12",
            Some("Repro on staging"),
        );
        task.parent = Some(parent.id);
        task.status = crate::model::Status::Done {
            completed_at: now(),
        };
        task.deleted_at = Some(now());
        let record = TaskRecord::from_task(&task);
        assert_eq!(record.status, StatusName::Done);
        assert_eq!(record.priority, Some(PriorityName::High));
        let text = serde_json::to_string(&record).unwrap();
        let positions: Vec<usize> = RECORD_KEYS
            .iter()
            .map(|key| {
                text.find(&format!("\"{key}\""))
                    .unwrap_or_else(|| panic!("{key}: {text}"))
            })
            .collect();
        assert!(positions.is_sorted(), "{text}");
        let value = serde_json::to_value(&record).unwrap();
        assert_eq!(
            value.as_object().unwrap().len(),
            RECORD_KEYS.len(),
            "{text}"
        );
        for part in [
            "\"status\":\"done\"",
            "\"priority\":\"high\"",
            "\"tags\":[\"api\",\"backend\"]",
            "\"recurrence\":{\"rule\":\"1w\",\"anchor\":\"2026-10-12\"}",
            "\"completed_at\":\"2026-10-09T10:00:00.123Z\"",
            "\"deleted_at\":\"2026-10-09T10:00:00.123Z\"",
            "\"notes\":\"Repro on staging\"",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert_eq!(record.parent_id, Some(parent.id.to_string()));
    }

    #[test]
    fn records_read_back() {
        let (_tmp, mut s) = service();
        add(&mut s, "a @work +x p:l due:2026-10-20");
        add_under(&mut s, "b", 1).unwrap();
        add(&mut s, "c every:2w due:today");
        let file = s.export(true).unwrap();
        let text = serde_json::to_string_pretty(&file).unwrap();
        let back: ExportFile = serde_json::from_str(&text).unwrap();
        assert_eq!(back, file);
    }

    #[test]
    fn unknown_fields_are_refused() {
        let base = r#"{"format": "ferrodo-export", "version": 1,
            "exported_at": "2026-10-09T10:00:00.123Z", "projects": [], "tasks": []"#;
        assert!(serde_json::from_str::<ExportFile>(&format!("{base}}}")).is_ok());
        assert!(serde_json::from_str::<ExportFile>(&format!("{base}, \"extra\": 1}}")).is_err());
        let task = r#"{"id": "x", "title": "t", "status": "open", "created_at": "c",
            "updated_at": "u", "short_id": 3}"#;
        let with_task = base.replace("\"tasks\": []", &format!("\"tasks\": [{task}]"));
        assert!(serde_json::from_str::<ExportFile>(&format!("{with_task}}}")).is_err());
        // Without the unknown key the same task reads, with defaults.
        let plain = with_task.replace(", \"short_id\": 3", "");
        let file: ExportFile = serde_json::from_str(&format!("{plain}}}")).unwrap();
        assert_eq!(file.tasks[0].tags, Vec::<String>::new());
        assert_eq!(file.tasks[0].notes, None);
    }

    fn read_error(text: &str) -> (String, &'static str) {
        read_export(text).unwrap_err()
    }

    const HEADER: &str = r#""format": "ferrodo-export", "version": 1,
        "exported_at": "2026-10-09T10:00:00.123Z", "projects": []"#;

    fn with_task(task: &str) -> String {
        format!("{{{HEADER}, \"tasks\": [{task}]}}")
    }

    const TASK: &str = r#"{"id": "01JA0000000000000000000010", "title": "t", "status": "open",
        "created_at": "2026-10-09T10:00:00.123Z", "updated_at": "2026-10-09T10:00:00.123Z"}"#;

    #[test]
    fn read_reports_paths() {
        assert!(read_export(&with_task(TASK)).is_ok());
        let (message, hint) = read_error(&with_task(&TASK.replace("\"title\"", "\"titel\"")));
        assert!(message.starts_with("tasks[0]"), "{message}");
        assert!(message.contains("titel"), "{message}");
        assert_eq!(hint, "nothing was imported");
        let (message, _) = read_error(&with_task(&TASK.replace("\"open\"", "\"closed\"")));
        assert!(message.starts_with("tasks[0].status: "), "{message}");
        let (message, _) = read_error(&format!(
            "{{{}, \"tasks\": []}}",
            HEADER.replace("\"version\": 1", "\"version\": \"1\"")
        ));
        assert!(message.starts_with("version: "), "{message}");
    }

    #[test]
    fn format_and_version() {
        let file = |format: &str, version: &str| {
            format!(
                "{{{}, \"tasks\": []}}",
                HEADER
                    .replace("ferrodo-export", format)
                    .replace("\"version\": 1", &format!("\"version\": {version}"))
            )
        };
        assert_eq!(
            read_error(&file("todo-backup", "1")),
            (
                "format: \"todo-backup\" is not a ferrodo export".to_string(),
                "nothing was imported"
            )
        );
        assert_eq!(
            read_error(&file("ferrodo-export", "2")),
            (
                "version: export version 2 is newer than this fdo reads (1)".to_string(),
                "upgrade fdo"
            )
        );
        assert_eq!(
            read_error(&file("ferrodo-export", "0")).0,
            "version: unknown export version 0"
        );
    }

    #[test]
    fn not_an_export() {
        let listing = r#"[{"short_id": 1, "id": "x"}]"#;
        for text in ["[]", "null", "\"x\"", "3", listing] {
            assert_eq!(
                read_error(text),
                (
                    ".: not a ferrodo export (expected an object with \"format\": \"ferrodo-export\")"
                        .to_string(),
                    "nothing was imported"
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn byte_order_mark_is_skipped() {
        let text = format!("\u{FEFF}{}", with_task(TASK));
        assert!(read_export(&text).is_ok(), "{:?}", read_export(&text).err());
    }

    #[test]
    fn wrong_shapes() {
        let listing = r#"[{"short_id": 1, "id": "x"}]"#;
        for text in ["", "[]", "{}", "null", listing, "{\"format\""] {
            let (message, hint) = read_error(text);
            assert!(!message.is_empty(), "{text}");
            assert_eq!(hint, "nothing was imported", "{text}");
        }
        assert!(
            read_error("{}").0.starts_with(".: "),
            "{}",
            read_error("{}").0
        );
    }

    #[test]
    fn keys_in_documented_order() {
        let (_tmp, mut s) = service();
        let parent = add(&mut s, "Plan trip @home +travel every:week due:today");
        let sub = add_under(&mut s, "pack", 1).unwrap();
        let text = serde_json::to_string(&TaskJson::new(&parent, false, &[sub])).unwrap();
        let positions: Vec<usize> = KEYS
            .iter()
            .map(|key| {
                text.find(&format!("\"{key}\""))
                    .unwrap_or_else(|| panic!("{key}: {text}"))
            })
            .collect();
        assert!(positions.is_sorted(), "{text}");
    }
}
