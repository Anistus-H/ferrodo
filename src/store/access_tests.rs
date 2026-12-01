//! Tests for `Store::read`, `Store::write`, `Reader` and `Writer`.

use std::collections::BTreeSet;

use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::params;

use super::write::Writer;
use super::{Operation, Store};
use crate::error::Error;
use crate::error::Result;
use crate::model::{
    Priority, Project, ProjectId, ProjectName, ProjectRef, Schedule, ShortId, Status, Tag, TagId,
    TagName, Task, TaskId, Title,
};
use crate::parse::parse_rule;

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn d(s: &str) -> Date {
    s.parse().unwrap()
}

fn now() -> Timestamp {
    ts("2026-10-09T10:00:00.123Z")
}

fn op(description: &str) -> Operation {
    Operation {
        description: description.to_string(),
        now: now(),
        undo_depth: 100,
    }
}

/// A fresh store in a temporary directory (kept alive by the returned guard).
fn store() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("ferrodo.db")).unwrap();
    (tmp, store)
}

fn project(name: &str, n: u128) -> Project {
    Project {
        id: ProjectId::from_parts(now(), n),
        name: ProjectName::new(name).unwrap(),
        created_at: now(),
        updated_at: now(),
        deleted_at: None,
    }
}

fn tag(name: &str, n: u128) -> Tag {
    Tag {
        id: TagId::from_parts(now(), n),
        name: TagName::new(name).unwrap(),
        created_at: now(),
        updated_at: now(),
        deleted_at: None,
    }
}

fn task(short_id: u64, title: &str) -> Task {
    Task {
        id: TaskId::from_parts(now(), u128::from(short_id)),
        short_id: ShortId::new(short_id).unwrap(),
        title: Title::new(title).unwrap(),
        notes: None,
        status: Status::Open,
        priority: None,
        schedule: Schedule::Unscheduled,
        project: None,
        tags: BTreeSet::new(),
        parent: None,
        created_at: now(),
        updated_at: now(),
        deleted_at: None,
    }
}

/// Takes a short ID. (A plain function, not `Writer::next_short_id`, which
/// is tied to one writer lifetime and so does not fit `Store::write`.)
fn take_id(w: &mut Writer<'_>) -> Result<ShortId> {
    w.next_short_id()
}

fn names(list: &[&str]) -> BTreeSet<TagName> {
    list.iter().map(|n| TagName::new(n).unwrap()).collect()
}

/// Inserts the tags `a`, `b`, `c` and the project `work`.
fn seed(store: &mut Store) -> Project {
    let work = project("Work", 1);
    store
        .write(&op("seed"), |w| {
            w.insert_project(&work)?;
            for (i, name) in ["a", "b", "c"].iter().enumerate() {
                w.insert_tag(&tag(name, 10 + i as u128))?;
            }
            Ok(())
        })
        .unwrap();
    work
}

fn undo_rows(store: &Store) -> Vec<(String, String, Option<String>)> {
    let mut stmt = store
        .conn
        .prepare("SELECT table_name, description, before_json FROM undo_log ORDER BY seq")
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn projects_and_tags_round_trip() {
    let (_tmp, mut store) = store();
    let work = seed(&mut store);
    let (found_project, found_tag) = store
        .read(|r| {
            Ok((
                r.project_by_name(&ProjectName::new("work").unwrap())?,
                r.tag_by_name(&TagName::new("b").unwrap())?,
            ))
        })
        .unwrap();
    assert_eq!(found_project, Some(work));
    assert_eq!(found_tag, Some(tag("b", 11)));
}

#[test]
fn tasks_round_trip_with_every_field() {
    let (_tmp, mut store) = store();
    let work = seed(&mut store);
    let parent = task(1, "Parent");
    let mut tasks = vec![parent.clone()];
    let schedules = [
        Schedule::Unscheduled,
        Schedule::Due(d("2026-10-20")),
        Schedule::Recurring {
            due: d("2026-10-20"),
            recurrence: crate::model::Recurrence {
                rule: parse_rule("2w").unwrap(),
                anchor: d("2026-10-06"),
            },
        },
    ];
    let priorities = [
        None,
        Some(Priority::Low),
        Some(Priority::Med),
        Some(Priority::High),
    ];
    let tag_sets = [names(&[]), names(&["a"]), names(&["a", "b", "c"])];
    let mut n = 2;
    for schedule in &schedules {
        for priority in priorities {
            for tags in &tag_sets {
                let mut t = task(n, &format!("Task {n}"));
                t.schedule = *schedule;
                t.priority = priority;
                t.tags = tags.clone();
                if n % 2 == 0 {
                    t.project = Some(ProjectRef {
                        id: work.id,
                        name: work.name.clone(),
                    });
                    t.notes = Some("a\n\"b\" \\ é".to_string());
                }
                if n % 3 == 0 {
                    t.status = Status::Done {
                        completed_at: ts("2026-10-09T11:00:00.456Z"),
                    };
                }
                if n % 5 == 0 {
                    t.parent = Some(parent.id);
                }
                if n % 7 == 0 {
                    t.deleted_at = Some(ts("2026-10-09T12:00:00.789Z"));
                }
                tasks.push(t);
                n += 1;
            }
        }
    }
    store
        .write(&op("add"), |w| {
            for t in &tasks {
                w.insert_task(t)?;
            }
            Ok(())
        })
        .unwrap();
    for t in &tasks {
        let found = store.read(|r| r.task(t.id)).unwrap();
        assert_eq!(found.as_ref(), Some(t), "short id {}", t.short_id.get());
    }
}

#[test]
fn lookups_skip_deleted_rows() {
    let (_tmp, mut store) = store();
    let mut work = seed(&mut store);
    let live = task(1, "Live");
    let mut deleted = task(2, "Gone");
    deleted.deleted_at = Some(now());
    work.deleted_at = Some(now());
    store
        .write(&op("x"), |w| {
            w.insert_task(&live)?;
            w.insert_task(&deleted)?;
            w.update_project(&work)
        })
        .unwrap();
    store
        .read(|r| {
            assert_eq!(
                r.task_by_short_id(ShortId::new(1).unwrap())?,
                Some(live.clone())
            );
            assert_eq!(r.task_by_short_id(ShortId::new(2).unwrap())?, None);
            assert_eq!(r.task(deleted.id)?, Some(deleted.clone()));
            assert_eq!(r.project_by_name(&ProjectName::new("WORK").unwrap())?, None);
            Ok(())
        })
        .unwrap();
}

#[test]
fn project_lookup_ignores_case() {
    let (_tmp, mut store) = store();
    let work = seed(&mut store);
    let found = store
        .read(|r| r.project_by_name(&ProjectName::new("WORK").unwrap()))
        .unwrap();
    assert_eq!(found, Some(work));
}

#[test]
fn subtasks_are_ordered_and_live_tasks_are_live() {
    let (_tmp, mut store) = store();
    let parent = task(1, "Parent");
    let mut late = task(2, "Late child");
    late.parent = Some(parent.id);
    late.created_at = ts("2026-10-09T12:00:00.000Z");
    let mut early = task(3, "Early child");
    early.parent = Some(parent.id);
    early.created_at = ts("2026-10-09T11:00:00.000Z");
    let mut gone = task(4, "Deleted child");
    gone.parent = Some(parent.id);
    gone.deleted_at = Some(now());
    store
        .write(&op("x"), |w| {
            for t in [&parent, &late, &early, &gone] {
                w.insert_task(t)?;
            }
            Ok(())
        })
        .unwrap();
    let (subtasks, live) = store
        .read(|r| Ok((r.subtasks(parent.id)?, r.live_tasks()?)))
        .unwrap();
    let ids = |list: &[Task]| list.iter().map(|t| t.short_id.get()).collect::<Vec<_>>();
    assert_eq!(ids(&subtasks), [3, 2]);
    // `live_tasks` has no order; the views sort.
    let mut live = ids(&live);
    live.sort_unstable();
    assert_eq!(live, [1, 2, 3]);
}

#[test]
fn update_task_syncs_tags() {
    let (_tmp, mut store) = store();
    seed(&mut store);
    let mut t = task(1, "x");
    t.tags = names(&["a", "b"]);
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    t.tags = names(&["b", "c"]);
    store.write(&op("edit"), |w| w.update_task(&t)).unwrap();
    assert_eq!(
        store.read(|r| r.task(t.id)).unwrap().unwrap().tags,
        names(&["b", "c"])
    );
    let rows: i64 = store
        .conn
        .query_row("SELECT count(*) FROM task_tags", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 2);
}

#[test]
fn a_deleted_tag_stays_linked() {
    let (_tmp, mut store) = store();
    seed(&mut store);
    let mut t = task(1, "x");
    t.tags = names(&["a"]);
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    let mut a = tag("a", 10);
    a.deleted_at = Some(now());
    store
        .write(&op("delete tag"), |w| w.update_tag(&a))
        .unwrap();

    let loaded = store.read(|r| r.task(t.id)).unwrap().unwrap();
    assert_eq!(loaded.tags, names(&["a"]));
    let mut renamed = loaded.clone();
    renamed.title = Title::new("y").unwrap();
    store
        .write(&op("edit"), |w| w.update_task(&renamed))
        .unwrap();

    let mut more = renamed.clone();
    more.tags = names(&["a", "zzz"]);
    let err = store
        .write(&op("edit"), |w| w.update_task(&more))
        .unwrap_err();
    assert!(
        matches!(
            err,
            Error::BadRow {
                table: "task_tags",
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn short_ids_count_up() {
    let (_tmp, mut store) = store();
    let ids: Vec<u64> = (0..3)
        .map(|_| store.write(&op("x"), take_id).unwrap().get())
        .collect();
    assert_eq!(ids, [1, 2, 3]);
}

#[test]
fn every_write_is_logged_in_one_group() {
    let (_tmp, mut store) = store();
    seed(&mut store);
    store.conn.execute("DELETE FROM undo_log", []).unwrap();
    let mut t = task(1, "x");
    t.tags = names(&["a", "b"]);
    store
        .write(&op("add"), |w| {
            w.insert_task(&t)?;
            w.set_description("add 1".to_string());
            Ok(())
        })
        .unwrap();
    let rows = undo_rows(&store);
    let tables: Vec<&str> = rows.iter().map(|(t, _, _)| t.as_str()).collect();
    assert_eq!(tables, ["tasks", "task_tags", "task_tags"]);
    assert!(
        rows.iter()
            .all(|(_, desc, before)| desc == "add 1" && before.is_none())
    );
    let groups: i64 = store
        .conn
        .query_row("SELECT count(DISTINCT group_id) FROM undo_log", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(groups, 1);

    store.write(&op("plain"), take_id).unwrap();
    store.write(&op("touch"), |w| w.update_task(&t)).unwrap();
    assert_eq!(undo_rows(&store).last().unwrap().1, "touch");
}

#[test]
fn updates_log_the_old_values() {
    let (_tmp, mut store) = store();
    let mut t = task(1, "Old title");
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    t.title = Title::new("New title").unwrap();
    store.write(&op("edit"), |w| w.update_task(&t)).unwrap();
    let old: String = store
        .conn
        .query_row(
            "SELECT json_extract(before_json, '$.title') FROM undo_log
             WHERE description = 'edit'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(old, "Old title");
}

#[test]
fn a_failed_write_changes_nothing() {
    let (_tmp, mut store) = store();
    let err = store
        .write(&op("add"), |w| {
            w.next_short_id()?;
            w.insert_task(&task(1, "x"))?;
            Err::<(), _>(Error::EmptyTitle)
        })
        .unwrap_err();
    assert!(matches!(err, Error::EmptyTitle));
    let count = |sql: &str| -> i64 { store.conn.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(count("SELECT count(*) FROM tasks"), 0);
    assert_eq!(count("SELECT count(*) FROM undo_log"), 0);
    let next = store.write(&op("x"), take_id).unwrap();
    assert_eq!(next.get(), 1);
}

#[test]
fn hand_edited_bad_values_are_reported() {
    let (_tmp, mut store) = store();
    let t = task(1, "x");
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    let key = t.id.to_string();
    for (column, value) in [
        ("due_date", "'tomorrow'"),
        ("created_at", "'yesterday'"),
        ("short_id", "-5"), // the schema CHECK already refuses a bad priority
    ] {
        store
            .conn
            .execute(
                &format!("UPDATE tasks SET {column} = {value} WHERE id = ?1"),
                params![key],
            )
            .unwrap();
        let err = store.read(|r| r.task(t.id)).unwrap_err();
        match err {
            Error::BadRow {
                table, column: bad, ..
            } => assert_eq!((table, bad), ("tasks", column)),
            other => panic!("{column}: {other:?}"),
        }
        store.write(&op("fix"), |w| w.update_task(&t)).unwrap();
    }
    store
        .conn
        .execute(
            "UPDATE tasks SET due_date = '2026-10-20', recur_rule = 'often',
             recur_anchor = '2026-10-20' WHERE id = ?1",
            params![key],
        )
        .unwrap();
    assert!(matches!(
        store.read(|r| r.task(t.id)).unwrap_err(),
        Error::BadRow {
            column: "recur_rule",
            ..
        }
    ));
}

// ---- undo --------------------------------------------------------------

fn undo_at() -> Timestamp {
    ts("2026-10-09T15:00:00.000Z")
}

fn count(store: &Store, sql: &str) -> i64 {
    store.conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[test]
fn undo_with_an_empty_log_does_nothing() {
    let (_tmp, mut store) = store();
    assert_eq!(store.undo(undo_at()).unwrap(), None);
}

#[test]
fn undo_removes_inserted_rows_in_the_right_order() {
    let (_tmp, mut store) = store();
    let work = project("work", 1);
    let mut t = task(1, "x");
    t.project = Some(ProjectRef {
        id: work.id,
        name: work.name.clone(),
    });
    t.tags = names(&["a"]);
    store
        .write(&op("add"), |w| {
            w.insert_project(&work)?;
            w.insert_tag(&tag("a", 10))?;
            take_id(w)?;
            w.insert_task(&t)?;
            w.set_description("add 1".to_string());
            Ok(())
        })
        .unwrap();
    assert_eq!(store.undo(undo_at()).unwrap().as_deref(), Some("add 1"));
    for table in ["tasks", "projects", "tags", "task_tags", "undo_log"] {
        assert_eq!(
            count(&store, &format!("SELECT count(*) FROM {table}")),
            0,
            "{table}"
        );
    }
}

#[test]
fn undo_restores_old_values_with_a_new_updated_at() {
    let (_tmp, mut store) = store();
    seed(&mut store);
    let mut t = task(1, "Old");
    t.tags = names(&["a", "b"]);
    t.priority = Some(Priority::Low);
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();

    let mut edited = t.clone();
    edited.title = Title::new("New").unwrap();
    edited.priority = Some(Priority::High);
    edited.tags = names(&["c"]);
    edited.updated_at = ts("2026-10-09T14:00:00.000Z");
    store
        .write(&op("edit 1"), |w| w.update_task(&edited))
        .unwrap();

    assert_eq!(store.undo(undo_at()).unwrap().as_deref(), Some("edit 1"));
    let restored = store.read(|r| r.task(t.id)).unwrap().unwrap();
    let mut expected = t.clone();
    expected.updated_at = undo_at();
    assert_eq!(restored, expected);
}

#[test]
fn undo_brings_back_a_soft_deleted_task() {
    let (_tmp, mut store) = store();
    let t = task(1, "x");
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    let mut deleted = t.clone();
    deleted.deleted_at = Some(now());
    store
        .write(&op("delete 1"), |w| w.update_task(&deleted))
        .unwrap();
    store.undo(undo_at()).unwrap();
    let back = store.read(|r| r.task_by_short_id(t.short_id)).unwrap();
    assert!(back.is_some_and(|b| b.deleted_at.is_none()));
}

#[test]
fn undo_goes_back_one_group_at_a_time() {
    let (_tmp, mut store) = store();
    store
        .write(&op("first"), |w| w.insert_task(&task(1, "a")))
        .unwrap();
    store
        .write(&op("second"), |w| w.insert_task(&task(2, "b")))
        .unwrap();
    assert_eq!(store.undo(undo_at()).unwrap().as_deref(), Some("second"));
    assert_eq!(store.undo(undo_at()).unwrap().as_deref(), Some("first"));
    assert_eq!(store.undo(undo_at()).unwrap(), None);
}

#[test]
fn undo_restores_text_exactly() {
    let (_tmp, mut store) = store();
    let mut t = task(1, r#"Say "hi" \ to José ✓"#);
    t.notes = Some("line1\nline2 \"q\" \\ é ✓\t".to_string());
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    let mut edited = t.clone();
    edited.title = Title::new("plain").unwrap();
    edited.notes = None;
    store
        .write(&op("edit"), |w| w.update_task(&edited))
        .unwrap();
    store.undo(undo_at()).unwrap();
    let back = store.read(|r| r.task(t.id)).unwrap().unwrap();
    assert_eq!(back.title, t.title);
    assert_eq!(back.notes, t.notes);
}

#[test]
fn undo_never_gives_a_short_id_back() {
    let (_tmp, mut store) = store();
    let first = store.write(&op("add"), take_id).unwrap();
    store.undo(undo_at()).unwrap();
    let second = store.write(&op("add"), take_id).unwrap();
    assert_eq!((first.get(), second.get()), (1, 2));
}

#[test]
fn the_log_keeps_only_the_newest_groups() {
    let (_tmp, mut store) = store();
    for n in 1..=3 {
        let op = Operation {
            undo_depth: 2,
            ..op(&format!("add {n}"))
        };
        store.write(&op, |w| w.insert_task(&task(n, "x"))).unwrap();
    }
    assert_eq!(
        count(&store, "SELECT count(DISTINCT group_id) FROM undo_log"),
        2
    );
    assert_eq!(store.undo(undo_at()).unwrap().as_deref(), Some("add 3"));
    assert_eq!(store.undo(undo_at()).unwrap().as_deref(), Some("add 2"));
    assert_eq!(store.undo(undo_at()).unwrap(), None);
}

/// A second connection that holds the write lock until dropped.
fn hold_write_lock(tmp: &tempfile::TempDir) -> rusqlite::Connection {
    let other = rusqlite::Connection::open(tmp.path().join("ferrodo.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    other
}

#[test]
fn a_held_lock_gives_a_busy_error() {
    let (tmp, mut store) = store();
    store.set_busy_timeout(std::time::Duration::from_millis(50));
    let _lock = hold_write_lock(&tmp);
    let err = store.write(&op("add"), take_id).unwrap_err();
    assert!(matches!(err, Error::DatabaseBusy), "{err:?}");
    assert_eq!(err.hint(), Some("another fdo is writing; try again"));
    let err = store.undo(undo_at()).unwrap_err();
    assert!(matches!(err, Error::DatabaseBusy), "{err:?}");
}

#[test]
fn reading_works_while_another_process_writes() {
    let (tmp, mut store) = store();
    store
        .write(&op("add"), |w| w.insert_task(&task(1, "x")))
        .unwrap();
    let _lock = hold_write_lock(&tmp);
    // `Reader::live_tasks` itself is tied to one reader lifetime and does
    // not fit `Store::read`, so the closure stays.
    #[allow(clippy::redundant_closure_for_method_calls)]
    let live = store.read(|r| r.live_tasks()).unwrap();
    assert_eq!(live.len(), 1);
}

#[test]
fn values_of_the_wrong_type_are_reported() {
    let (_tmp, mut store) = store();
    let t = task(1, "x");
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    let key = t.id.to_string();
    for (column, value) in [
        ("priority", "2.5"), // passes the schema CHECK, but is not an integer
        ("short_id", "'abc'"),
        ("notes", "x'00ff'"), // a BLOB
    ] {
        store
            .conn
            .execute(
                &format!("UPDATE tasks SET {column} = {value} WHERE id = ?1"),
                params![key],
            )
            .unwrap();
        match store.read(|r| r.task(t.id)).unwrap_err() {
            Error::BadRow {
                table,
                key: got,
                column: bad,
            } => {
                assert_eq!((table, got.as_str(), bad), ("tasks", key.as_str(), column));
            }
            other => panic!("{column}: {other:?}"),
        }
        store
            .conn
            .execute(
                "UPDATE tasks SET priority = 0, short_id = 1, notes = NULL WHERE id = ?1",
                params![key],
            )
            .unwrap();
    }
}

#[test]
fn bad_project_and_tag_rows_are_reported() {
    let (_tmp, mut store) = store();
    let work = seed(&mut store);
    let mut t = task(1, "x");
    t.project = Some(ProjectRef {
        id: work.id,
        name: work.name.clone(),
    });
    t.tags = names(&["a"]);
    store.write(&op("add"), |w| w.insert_task(&t)).unwrap();
    let key = t.id.to_string();
    let tag_a = TagId::from_parts(now(), 10).to_string();
    #[allow(clippy::redundant_closure_for_method_calls)]
    let load = |store: &mut Store| store.read(|r| r.live_tasks()).unwrap_err();
    let reported = |err: Error| match err {
        Error::BadRow { table, key, column } => (table, key, column),
        other => panic!("{other:?}"),
    };

    // A bad tag name is reported against the tag row.
    store
        .conn
        .execute("UPDATE tags SET name = 'A b' WHERE id = ?1", params![tag_a])
        .unwrap();
    assert_eq!(reported(load(&mut store)), ("tags", tag_a.clone(), "name"));
    store
        .conn
        .execute("UPDATE tags SET name = 'a' WHERE id = ?1", params![tag_a])
        .unwrap();

    // Project problems are reported against the task's project_id.
    store
        .conn
        .execute("UPDATE projects SET name = 'bad name'", [])
        .unwrap();
    assert_eq!(
        reported(load(&mut store)),
        ("tasks", key.clone(), "project_id")
    );
    store
        .conn
        .execute("UPDATE projects SET name = 'Work'", [])
        .unwrap();
    store
        .conn
        .pragma_update(None, "foreign_keys", "OFF")
        .unwrap();
    for value in ["'no-such-project'", "5"] {
        store
            .conn
            .execute(
                &format!("UPDATE tasks SET project_id = {value} WHERE id = ?1"),
                params![key],
            )
            .unwrap();
        assert_eq!(
            reported(load(&mut store)),
            ("tasks", key.clone(), "project_id"),
            "{value}"
        );
    }

    // Fixed again, everything loads.
    store
        .conn
        .execute(
            "UPDATE tasks SET project_id = ?1 WHERE id = ?2",
            params![work.id.to_string(), key],
        )
        .unwrap();
    #[allow(clippy::redundant_closure_for_method_calls)]
    let live = store.read(|r| r.live_tasks()).unwrap();
    assert_eq!(live, vec![t]);
}

#[test]
fn many_tasks_load_with_their_own_tags() {
    let (_tmp, mut store) = store();
    seed(&mut store);
    let tasks: Vec<Task> = (1..=50)
        .map(|n| {
            let mut t = task(n, "x");
            t.tags = match n % 3 {
                0 => names(&[]),
                1 => names(&["a"]),
                _ => names(&["b", "c"]),
            };
            t
        })
        .collect();
    store
        .write(&op("add"), |w| {
            tasks.iter().try_for_each(|t| w.insert_task(t))
        })
        .unwrap();
    #[allow(clippy::redundant_closure_for_method_calls)]
    // see reading_works_while_another_process_writes
    let live = store.read(|r| r.live_tasks()).unwrap();
    assert_eq!(live, tasks);
}

#[test]
fn tasks_created_in_the_same_millisecond_keep_their_short_id_order() {
    let (_tmp, mut store) = store();
    let parent = task(1, "Parent");
    // Same created_at; the ULIDs' random parts are chosen to sort the
    // other way round.
    let mut first = task(2, "first");
    first.id = TaskId::from_parts(now(), u128::MAX);
    first.parent = Some(parent.id);
    let mut second = task(3, "second");
    second.id = TaskId::from_parts(now(), 0);
    second.parent = Some(parent.id);
    store
        .write(&op("x"), |w| {
            for t in [&parent, &first, &second] {
                w.insert_task(t)?;
            }
            Ok(())
        })
        .unwrap();
    let subtasks = store.read(|r| r.subtasks(parent.id)).unwrap();
    let short_ids: Vec<u64> = subtasks.iter().map(|t| t.short_id.get()).collect();
    assert_eq!(short_ids, [2, 3]);
}
