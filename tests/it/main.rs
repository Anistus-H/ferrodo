//! Integration tests: one test binary, so the library is linked once.

// A failing test should panic with the error.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod cli;
mod config;
mod docs;
mod exchange;
mod support;
