//! ferrodo: a local-first todo manager for the terminal.
//!
//! The `fdo` binary is a thin front end over this library, so the CLI, the
//! TUI and the integration tests all share the same engine.

pub mod cli;
pub mod clock;
pub mod config;
pub mod error;
pub mod exchange;
pub mod model;
pub mod parse;
pub mod recur;
pub mod service;
pub mod store;
// Wired to `fdo` in the last step of the TUI work; until then only tests use it.
#[cfg_attr(not(test), expect(dead_code))]
#[cfg_attr(test, allow(dead_code))]
pub(crate) mod tui;

pub use error::{Error, Result};
