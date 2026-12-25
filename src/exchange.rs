//! The public JSON shapes: `--json` output now, `fdo export` later.
//!
//! These structs mirror the documented shape field for field (declaration
//! order is key order), so the internal model can change without changing
//! what scripts read. Breaking changes here need a major version bump.
//! They are built from model types only.

use serde::Serialize;

use crate::model::{Priority, ProjectRef, TagName, Task, timestamp_text};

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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecurrenceJson {
    /// The rule as typed after `every:`, normalized (`1d`, `2w`, `weekday`,
    /// `mon,thu`).
    pub rule: String,
    /// The date the series is computed from, `YYYY-MM-DD`.
    pub anchor: String,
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
            recurrence: task.schedule.recurrence().map(|r| RecurrenceJson {
                rule: r.rule.to_string(),
                anchor: r.anchor.to_string(),
            }),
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
