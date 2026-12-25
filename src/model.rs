//! Plain data types shared by every layer of ferrodo.
//!
//! Nothing here does I/O. Each type enforces the rules that concern only
//! itself, so an invalid value cannot be constructed: a done status always
//! has a completion time, a recurring task always has a due date, and names
//! and titles are checked when they are created. Rules that involve several
//! tasks (subtasks, project uniqueness) belong to the service.
//!
//! Constructors that validate return `Option<Self>`. The model does not know
//! what the user typed, so callers (the parser, the store) turn `None` into
//! an error with the right context.

mod ids;
mod name;
mod priority;
mod project;
mod recurrence;
mod status;
mod tag;
mod task;
mod time;

pub use ids::{ProjectId, ShortId, TagId, TaskId};
pub use name::{ProjectName, TagName};
pub use priority::Priority;
pub use project::{Project, ProjectRef};
pub use recurrence::{Interval, RecurRule, Recurrence, Unit, WeekdaySet};
pub use status::Status;
pub use tag::Tag;
pub(crate) use task::{MAX_TITLE_CHARS, is_forbidden_in_title};
pub use task::{Schedule, Task, Title};
pub use time::timestamp_text;
