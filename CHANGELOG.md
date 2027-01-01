# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2027-01-02

### Added

- A full-screen terminal UI: run `fdo` (or `fdo tui`) to browse your views, projects and tags,
  fold subtasks, read a task's details, group by project and show tags or done tasks. It draws in
  graphite and steel blue (your terminal's own colours if it can't show 24-bit colour) and picks up
  changes made from the command line within a second.
- Change tasks from the TUI: `x` completes or reopens, `a` adds (with the view's project, tag or
  `due:today` filled in), `A` adds a subtask, `e` edits the whole line, `n` opens the notes in your
  editor, `dd` deletes, `p` cycles the priority, `>` / `<` nest and un-nest, and `u` undoes. Deleting
  a task with subtasks or completing one with open subtasks asks first; a refused line keeps your
  text and says why. Pasted text goes into the box as one line.
- Live search in the TUI: `/` filters the current view as you type, with the same words as
  `fdo list`; `esc` clears it.
- TUI settings in the config file: `ui.theme` (ferrodo dark and light, Catppuccin Mocha, Tokyo
  Night, or your terminal's own colours), `ui.accent`, `ui.borders`, single colours in `[colors]`,
  your own keys in `[keys]`, and `ui.sidebar`, `ui.detail_pane`, `ui.auto_detail_min_width` and
  `ui.confirm_delete`. `?` shows the keys in groups.
- `,,` in the TUI opens the config file in your editor and applies it when you close it; a
  mistake keeps the old settings and says where it is. `fdo config edit` does the same from the
  command line, then checks the file.

### Changed

- `fdo config init` lists every TUI key with its default, so you can see it before changing it.
- "did you mean …?" in config errors now needs a closer match for short names.

## [0.1.1] - 2027-01-01

### Added

- Listings in a terminal end with a summary line, e.g. `6 tasks · 2 due today · 1 overdue`.
  Piped output and `--json` are unchanged.

### Changed

- Colour in listings (priorities, projects, tags, a bold header; done tasks in the done view dimmed
  and struck through), in `fdo show`, in the `added` / `completed` / `reopened` / `deleted` /
  `undid:` messages, and in `error:` / `hint:` labels. It uses only the 16 terminal colours, so it
  follows your theme; `NO_COLOR` and `--color` work as before, and errors check their own stream.

## [0.1.0] - 2026-12-31

The first release: the complete command line. A full-screen terminal UI is planned for 0.2.0.

### Added

- Quick-add: `fdo add Fix login bug @work +backend p:h due:fri every:week`, with projects, tags,
  priorities, due dates (`today`, `fri`, `+3d`, `2026-10-20`, …) and repeating tasks.
- Subtasks (one level), notes written in your editor, and `fdo show` for one task in full.
- Views: `list` (`ls`), `today`, `upcoming`, `inbox` and `list --view done`, all narrowed by
  filter words (`@work +bug -old p:h by:fri is:done text`).
- `fdo edit`, `fdo note`, `done` (with `--force` for subtasks), `reopen`, `delete` (`rm`), and
  `undo` for every change.
- Repeating tasks: completing one creates the next, on the schedule's own dates.
- Projects and tags: `fdo projects`, `fdo tags`, and `project rename` / `tag rename`, which merge
  into an existing name.
- `--json` output for every listing, `show`, `projects` and `tags`.
- Backups: `fdo export` and `fdo import` (merge, or `--replace --yes`), checked completely before
  anything changes, and undoable.
- A config file (`fdo config init`, `path`, `check`) with five settings; every mistake is reported
  with its line and column.
- Shell completions (`fdo completions bash|zsh|fish|elvish`) and a man page (`fdo man`).
- Prebuilt Linux binaries (x86_64, arm64, static musl) with a one-line installer.

[Unreleased]: https://github.com/Anistus-H/ferrodo/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/Anistus-H/ferrodo/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/Anistus-H/ferrodo/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/Anistus-H/ferrodo/releases/tag/v0.1.0
