//! The message lines the commands print on success.

use std::collections::HashSet;

use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::format;
use super::style::{self, Role};
use super::table::{Cell, Line, Table};
use crate::model::{Priority, RecurRule, ShortId, Task, Unit, WeekdaySet};
use crate::service::{
    CompleteReport, DeleteReport, EditReport, RenameOutcome, RenameReport, ReopenReport,
    TaskDetail, ViewRow, matched_count,
};

use super::commands::Output;

/// `added 12: Fix login bug`
pub(crate) fn added(task: &Task) -> String {
    format!("added {}: {}", task.short_id.get(), task.title)
}

/// `edited 12`, `edited 4 (subtasks 5 6 moved with it)`, or `12 unchanged`.
pub(crate) fn edited(report: &EditReport) -> String {
    let id = report.task.short_id.get();
    if !report.changed {
        return format!("{id} unchanged");
    }
    if report.subtasks_moved.is_empty() {
        return format!("edited {id}");
    }
    let moved: Vec<String> = report
        .subtasks_moved
        .iter()
        .map(|sub| sub.get().to_string())
        .collect();
    format!("edited {id} (subtasks {} moved with it)", moved.join(" "))
}

/// `renamed project work to job (6 tasks)`, `merged tag bug into defect
/// (1 task moved)`, or `project work unchanged`; `kind` is `project` or
/// `tag`.
pub(crate) fn renamed(kind: &str, report: &RenameReport) -> String {
    let tasks = match report.tasks {
        1 => "1 task".to_string(),
        n => format!("{n} tasks"),
    };
    let RenameReport { old, new, .. } = report;
    match report.outcome {
        RenameOutcome::Renamed => format!("renamed {kind} {old} to {new} ({tasks})"),
        RenameOutcome::Merged => format!("merged {kind} {old} into {new} ({tasks} moved)"),
        RenameOutcome::Unchanged => format!("{kind} {old} unchanged"),
    }
}

/// `undid: complete 12`, or `nothing to undo`.
pub(crate) fn undid(description: Option<&str>) -> String {
    match description {
        Some(description) => format!("undid: {description}"),
        None => "nothing to undo".to_string(),
    }
}

/// One line per requested task, in the order asked for, then one per parent
/// completed because its last subtask was:
///
/// - `completed 12`, `completed 4 (with subtasks 5 6)` (forced),
///   `completed 4 (its last subtask is done)`;
/// - a recurring task adds `; next: 31 due 2026-10-13`, or `; no later date
///   in its series`;
/// - `12 was already done`.
pub(crate) fn completed(report: &CompleteReport, ids: &[ShortId]) -> Vec<String> {
    let line = |id: ShortId, note: &str| {
        let series = if let Some(next) = report.next.iter().find(|n| n.completed == id) {
            format!("; next: {} due {}", next.next.get(), next.due)
        } else if report.series_ended.contains(&id) {
            "; no later date in its series".to_string()
        } else {
            String::new()
        };
        format!("completed {}{note}{series}", id.get())
    };
    let mut lines: Vec<String> = in_request_order(ids)
        .map(|id| {
            if report.already_done.contains(&id) {
                return format!("{} was already done", id.get());
            }
            let subtasks = subtasks_of(id, &report.subtasks_completed);
            line(id, &subtasks)
        })
        .collect();
    lines.extend(
        report
            .parents_completed
            .iter()
            .map(|&parent| line(parent, " (its last subtask is done)")),
    );
    lines
}

/// `reopened 12` or `12 was already open` per requested task, in the order
/// asked for, then `reopened 4 (parent of 7)` per parent reopened with it.
pub(crate) fn reopened(report: &ReopenReport, ids: &[ShortId]) -> Vec<String> {
    let mut lines: Vec<String> = in_request_order(ids)
        .map(|id| {
            if report.already_open.contains(&id) {
                format!("{} was already open", id.get())
            } else {
                format!("reopened {}", id.get())
            }
        })
        .collect();
    lines.extend(
        report.parents_reopened.iter().map(|(parent, child)| {
            format!("reopened {} (parent of {})", parent.get(), child.get())
        }),
    );
    lines
}

/// `deleted 12`, or `deleted 4 (with subtasks 5 6)` with `force`, per task.
pub(crate) fn deleted(report: &DeleteReport) -> Vec<String> {
    report
        .deleted
        .iter()
        .map(|&id| {
            format!(
                "deleted {}{}",
                id.get(),
                subtasks_of(id, &report.subtasks_deleted)
            )
        })
        .collect()
}

/// The requested IDs, each once, in the order given.
fn in_request_order(ids: &[ShortId]) -> impl Iterator<Item = ShortId> + '_ {
    let mut seen = HashSet::new();
    ids.iter().copied().filter(move |id| seen.insert(*id))
}

/// ` (with subtasks 5 6)` for the `(parent, subtask)` pairs of `parent`, or
/// nothing.
fn subtasks_of(parent: ShortId, pairs: &[(ShortId, ShortId)]) -> String {
    let subtasks: Vec<String> = pairs
        .iter()
        .filter(|(p, _)| *p == parent)
        .map(|(_, sub)| sub.get().to_string())
        .collect();
    if subtasks.is_empty() {
        String::new()
    } else {
        format!(" (with subtasks {})", subtasks.join(" "))
    }
}

/// Which columns and grouping a listing uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// The DUE column (Today, Inbox, All).
    Due,
    /// Grouped under date lines, no DUE column (Upcoming).
    Upcoming,
    /// A DONE column with the completion date (Done).
    Done,
}

/// The lines of a listing; empty when there are no rows. In a terminal (a
/// width is set) the table is followed by a blank line and the dim
/// [`summary`].
pub(crate) fn listing(
    rows: &[ViewRow],
    layout: Layout,
    today: Date,
    output: &Output,
) -> Vec<String> {
    let mut lines = table(rows, layout, today, output);
    if output.width.is_some() && !lines.is_empty() {
        lines.push(String::new());
        let summary = summary(rows, layout, today);
        lines.push(style::paint(&summary, Role::Summary, output.color));
    }
    lines
}

/// `6 tasks · 2 due today · 1 overdue`: the listed tasks that match the
/// view and filter (top-level rows that aren't context rows, and subtasks
/// that match by themselves; not those shown only with their parent), then
/// how many open ones are due today and overdue, each only when above 0.
/// The Done view shows just the count.
fn summary(rows: &[ViewRow], layout: Layout, today: Date) -> String {
    let done_view = layout == Layout::Done;
    let tasks: Vec<&Task> = rows
        .iter()
        .filter(|row| !row.context)
        .map(|row| &row.task)
        .chain(rows.iter().flat_map(|row| {
            row.subtasks
                .iter()
                .zip(&row.subtask_matched)
                .filter(|(_, matched)| **matched)
                .map(|(sub, _)| sub)
        }))
        .collect();
    let mut parts = vec![count(matched_count(rows), "task")];
    if !done_view {
        let open_due = |due_on: &dyn Fn(Date) -> bool| {
            tasks
                .iter()
                .filter(|task| !task.status.is_done())
                .filter(|task| task.schedule.due().is_some_and(due_on))
                .count()
        };
        match open_due(&|due| due == today) {
            0 => {}
            n => parts.push(format!("{n} due today")),
        }
        match open_due(&|due| due < today) {
            0 => {}
            n => parts.push(format!("{n} overdue")),
        }
    }
    parts.join(" · ")
}

/// The table of a listing; empty when there are no rows.
///
/// Columns: ID, PRI, then DUE (or DONE; Upcoming is grouped under date
/// lines and has DUE only for subtasks' own dates), TITLE, and PROJECT and TAGS when any task in
/// the listing has one. Subtasks sit under their row with `├ [x]` / `└ [ ]`;
/// a context row's title is in parentheses (and dim); a parent shows
/// `(done/total)` over all its subtasks; a done task outside the Done view
/// is marked `[x]`.
fn table(rows: &[ViewRow], layout: Layout, today: Date, output: &Output) -> Vec<String> {
    if rows.is_empty() {
        return Vec::new();
    }
    let tasks = || {
        rows.iter()
            .flat_map(|row| std::iter::once(&row.task).chain(&row.subtasks))
    };
    let has_project = tasks().any(|task| task.project.is_some());
    let has_tags = tasks().any(|task| !task.tags.is_empty());
    // Upcoming's date lines give the top-level dates; a DUE column shows
    // subtasks' own dates when any has one.
    let subtask_due = layout == Layout::Upcoming
        && rows
            .iter()
            .flat_map(|row| &row.subtasks)
            .any(|sub| sub.schedule.due().is_some());

    let mut headers = vec!["ID", "PRI"];
    match layout {
        Layout::Due => headers.push("DUE"),
        Layout::Done => headers.push("DONE"),
        Layout::Upcoming if subtask_due => headers.push("DUE"),
        Layout::Upcoming => {}
    }
    let flex = headers.len();
    headers.push("TITLE");
    if has_project {
        headers.push("PROJECT");
    }
    if has_tags {
        headers.push("TAGS");
    }
    let mut right = vec![false; headers.len()];
    right[0] = true;

    // A row's cells; subtasks leave PROJECT empty (it is always the parent's).
    let cells = |task: &Task, title: Cell, top: bool| {
        let mut cells = vec![
            Cell::plain(task.short_id.get().to_string()),
            Cell::painted(
                format::priority(task.priority),
                priority_role(task.priority),
            ),
        ];
        match layout {
            Layout::Due => cells.push(due_cell(task, today, &output.date_format)),
            Layout::Upcoming if subtask_due && !top => {
                cells.push(due_cell(task, today, &output.date_format));
            }
            Layout::Upcoming if subtask_due => cells.push(Cell::plain("")),
            Layout::Done => cells.push(done_cell(task, today, output)),
            Layout::Upcoming => {}
        }
        cells.push(title);
        if has_project {
            let project = task.project.as_ref().filter(|_| top);
            cells.push(Cell::painted(
                project.map_or("", |p| p.name.as_str()),
                Role::Project,
            ));
        }
        if has_tags {
            cells.push(Cell::painted(format::tags(&task.tags), Role::Tag));
        }
        // Only done tasks: a context row in the done view is open.
        if layout == Layout::Done && task.status.is_done() {
            strike(&mut cells, flex);
        }
        cells
    };

    let mut lines = Vec::new();
    let mut heading = None;
    for row in rows {
        if layout == Layout::Upcoming {
            let date = upcoming_date(row);
            if date != heading {
                lines.extend(
                    date.map(|date| Line::Heading(date_heading(date, today, &output.date_format))),
                );
                heading = date;
            }
        }
        lines.push(Line::Row(cells(&row.task, row_title(row, layout), true)));
        for (n, sub) in row.subtasks.iter().enumerate() {
            let branch = if n + 1 == row.subtasks.len() {
                '└'
            } else {
                '├'
            };
            let mark = if sub.status.is_done() { "[x]" } else { "[ ]" };
            let title = format!("{branch} {mark} {}", sub.title);
            lines.push(Line::Row(cells(sub, Cell::plain(title), false)));
        }
    }
    Table {
        headers,
        right,
        flex,
        lines,
    }
    .render(output.width, output.color)
}

/// A task's DONE cell: the day it was completed.
fn done_cell(task: &Task, today: Date, output: &Output) -> Cell {
    Cell::plain(task.status.completed_at().map_or(String::new(), |at| {
        let date = at.to_zoned_datetime(output.tz.clone()).date();
        format::done_on(date, today, &output.date_format)
    }))
}

/// A done-view row: every cell dim, the title (column `title`) also struck
/// through.
fn strike(cells: &mut [Cell], title: usize) {
    for (column, cell) in cells.iter_mut().enumerate() {
        cell.paint = if column == title {
            Role::DoneTitle
        } else {
            Role::Done
        };
    }
}

/// How a priority marker is colored: `!!!` red, `!!` yellow, `!` dim.
fn priority_role(priority: Option<Priority>) -> Role {
    match priority {
        Some(Priority::High) => Role::PriorityHigh,
        Some(Priority::Med) => Role::PriorityMed,
        Some(Priority::Low) => Role::PriorityLow,
        None => Role::Plain,
    }
}

/// A task's DUE cell: its due words, red when overdue and yellow when due
/// today, but never colored once the task is done.
fn due_cell(task: &Task, today: Date, format: &str) -> Cell {
    match task.schedule.due() {
        None => Cell::plain(""),
        Some(due) if task.status.is_done() => Cell::plain(format::due(due, today, format).0),
        Some(due) => {
            let (text, paint) = format::due(due, today, format);
            Cell::painted(text, paint)
        }
    }
}

/// A top-level row's title cell: `(title)` dim for a context row, `[x]`
/// before a done task outside the Done view, and ` (done/total)` progress.
fn row_title(row: &ViewRow, layout: Layout) -> Cell {
    let task = &row.task;
    let title = if row.context {
        format!("({})", task.title)
    } else if task.status.is_done() && layout != Layout::Done {
        format!("[x] {}", task.title)
    } else {
        task.title.to_string()
    };
    let title = match row.subtask_counts {
        (_, 0) => title,
        (done, total) => format!("{title} ({done}/{total})"),
    };
    let paint = if row.context {
        Role::Context
    } else {
        Role::Plain
    };
    Cell::painted(title, paint)
}

/// The date an Upcoming row is listed under: its due date, or for a context
/// row the earliest due date of its subtasks.
pub(crate) fn upcoming_date(row: &ViewRow) -> Option<Date> {
    if row.context {
        row.subtasks
            .iter()
            .filter_map(|sub| sub.schedule.due())
            .min()
    } else {
        row.task.schedule.due()
    }
}

/// `Sat Oct 10 (tomorrow)`, `Mon Oct 12`, `Tue Jan 05 2027`: the weekday,
/// unless the date `format` shows one already, then the date in `format`.
pub(crate) fn date_heading(date: Date, today: Date, format: &str) -> String {
    let mut text = format::date(date, today, format);
    if !format::shows(format, "aAuw") {
        text = format!("{} {text}", date.strftime("%a"));
    }
    if today.tomorrow().is_ok_and(|tomorrow| tomorrow == date) {
        text.push_str(" (tomorrow)");
    }
    text
}

/// The lines of `fdo show`: the ID and title, labeled fields (left out when
/// empty), the subtasks, and the notes after a blank line.
pub(crate) fn detail(detail: &TaskDetail, today: Date, output: &Output) -> Vec<String> {
    let (tz, format) = (&output.tz, output.date_format.as_str());
    let task = &detail.task;
    let done = task.status.is_done();
    let color = output.color;
    let title = format!("{}  {}", task.short_id.get(), task.title);
    let mut lines = vec![style::paint(&title, Role::Title, color)];
    field(
        &mut lines,
        color,
        "Status",
        if done { "done" } else { "open" },
    );
    if let Some(project) = &task.project {
        let name = style::paint(project.name.as_str(), Role::Project, color);
        field(&mut lines, color, "Project", &name);
    }
    if let Some(parent) = &detail.parent {
        field(
            &mut lines,
            color,
            "Parent",
            &format!("{} {}", parent.short_id.get(), parent.title),
        );
    }
    if !task.tags.is_empty() {
        field(&mut lines, color, "Tags", &format::tags(&task.tags));
    }
    if let Some(priority) = task.priority {
        let name = match priority {
            Priority::High => "high",
            Priority::Med => "med",
            Priority::Low => "low",
        };
        field(&mut lines, color, "Priority", name);
    }
    if let Some(due) = task.schedule.due() {
        field(
            &mut lines,
            color,
            "Due",
            &due_in_detail(due, today, done, format),
        );
    }
    if let Some(recurrence) = task.schedule.recurrence() {
        let from = format::date(recurrence.anchor, today, format);
        let words = repeat_words(recurrence.rule);
        field(
            &mut lines,
            color,
            "Repeats",
            &format!("{words}, from {from}"),
        );
    }
    if !detail.subtasks.is_empty() {
        let finished = detail
            .subtasks
            .iter()
            .filter(|s| s.status.is_done())
            .count();
        let summary = format!("{finished}/{} done", detail.subtasks.len());
        field(&mut lines, color, "Subtasks", &summary);
        for sub in &detail.subtasks {
            let mark = if sub.status.is_done() { "[x]" } else { "[ ]" };
            let due = sub
                .schedule
                .due()
                .map(|due| format!("  {}", format::due(due, today, format).0))
                .unwrap_or_default();
            lines.push(format!(
                "      {} {mark} {}{due}",
                sub.short_id.get(),
                sub.title
            ));
        }
    }
    field(
        &mut lines,
        color,
        "Created",
        &time(task.created_at, today, tz, format),
    );
    if let Some(at) = task.status.completed_at() {
        field(&mut lines, color, "Completed", &time(at, today, tz, format));
    }
    if let Some(notes) = &task.notes {
        lines.push(String::new());
        // `lines` drops CR LF line endings too; a lone CR is escaped.
        lines.extend(notes.lines().map(escape_controls));
    }
    lines
}

/// One `fdo show` field: `    Status     open`, the label dim.
fn field(lines: &mut Vec<String>, color: bool, label: &str, value: &str) {
    let pad = " ".repeat(10usize.saturating_sub(label.len()));
    let label = style::paint(label, Role::Label, color);
    lines.push(format!("    {label}{pad} {value}"));
}

/// `Oct 04 (5 days overdue)`, `(today)`, `(tomorrow)`, `(in 3 days)`; just
/// the date for a done task.
pub(crate) fn due_in_detail(due: Date, today: Date, done: bool, format: &str) -> String {
    let date = format::date(due, today, format);
    if done {
        return date;
    }
    let days = (due - today).get_days();
    let when = match days {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        -1 => "1 day overdue".to_string(),
        n if n < 0 => format!("{} days overdue", -n),
        n => format!("in {n} days"),
    };
    format!("{date} ({when})")
}

/// `every day`, `every 2 weeks`, `every weekday`, `every mon, thu`.
pub(crate) fn repeat_words(rule: RecurRule) -> String {
    match rule {
        RecurRule::Every(interval) => {
            let unit = match interval.unit() {
                Unit::Day => "day",
                Unit::Week => "week",
                Unit::Month => "month",
                Unit::Year => "year",
            };
            match interval.count() {
                1 => format!("every {unit}"),
                n => format!("every {n} {unit}s"),
            }
        }
        RecurRule::On(days) if days == WeekdaySet::WEEKDAYS => "every weekday".to_string(),
        RecurRule::On(_) => format!("every {}", rule.to_string().replace(',', ", ")),
    }
}

/// A timestamp in `tz`: `Oct 09 10:00` (the date in `format`, with the year
/// when not this year).
fn time(at: jiff::Timestamp, today: Date, tz: &TimeZone, format: &str) -> String {
    let local = at.to_zoned_datetime(tz.clone());
    format!(
        "{} {}",
        format::date(local.date(), today, format),
        local.strftime("%H:%M")
    )
}

/// Notes as written, except control and invisible formatting characters
/// (other than newline and tab), shown as `\u{1b}` so they can't move the
/// cursor, recolor the terminal or hide text.
pub(crate) fn escape_controls(text: &str) -> String {
    text.chars()
        .map(|c| {
            if format::is_hidden(c) {
                format!("\\u{{{:x}}}", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// `name  count` lines, names padded, counts right-aligned.
pub(crate) fn counted(names: impl Iterator<Item = (String, usize)>) -> Vec<String> {
    let names: Vec<(String, String)> = names.map(|(name, n)| (name, n.to_string())).collect();
    let name_width = names.iter().map(|(name, _)| format::width(name)).max();
    let count_width = names.iter().map(|(_, n)| n.len()).max();
    let (Some(name_width), Some(count_width)) = (name_width, count_width) else {
        return Vec::new();
    };
    names
        .iter()
        .map(|(name, n)| {
            let pad = " ".repeat(name_width - format::width(name));
            format!("{name}{pad}  {n:>count_width$}")
        })
        .collect()
}

/// `exported 45 tasks and 3 projects to backup.json`.
pub(crate) fn exported(export: &crate::exchange::ExportFile, file: &std::path::Path) -> String {
    format!(
        "exported {} and {} to {}",
        count(export.tasks.len(), "task"),
        count(export.projects.len(), "project"),
        file.display()
    )
}

/// `imported: 40 added, 3 updated, 2 unchanged`, plus `, 7 deleted` when
/// replacing.
pub(crate) fn imported(
    report: &crate::service::ImportReport,
    mode: crate::service::ImportMode,
) -> String {
    let deleted = if mode == crate::service::ImportMode::Replace {
        format!(", {} deleted", report.deleted)
    } else {
        String::new()
    };
    format!(
        "imported: {} added, {} updated, {} unchanged{deleted}",
        report.added, report.updated, report.unchanged
    )
}

/// `1 task`, `2 tasks`.
fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}
