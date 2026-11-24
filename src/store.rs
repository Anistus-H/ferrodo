//! The SQLite database: the only code in ferrodo that talks to SQLite.

mod migrations;

pub use migrations::SCHEMA_VERSION;
