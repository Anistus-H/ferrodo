//! The full-screen terminal UI (`fdo` / `fdo tui`): an Elm-style loop over
//! the same service the CLI uses (spec §4.3).

mod action;
mod app;
mod keymap;
mod theme;
mod update;
mod widgets;
