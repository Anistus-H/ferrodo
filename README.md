<div align="center">

<h1>ferrodo</h1>

<p>
  <strong>A fast, local-first todo manager for the command line.</strong><br>
  Add a task in one line, see what's due, and keep everything in one file on your own machine.<br>
  No account, no server, no sync.
</p>

[![crates.io](https://img.shields.io/crates/v/ferrodo.svg)](https://crates.io/crates/ferrodo)
[![CI](https://github.com/Anistus-H/ferrodo/actions/workflows/ci.yml/badge.svg)](https://github.com/Anistus-H/ferrodo/actions/workflows/ci.yml)
[![License](https://img.shields.io/crates/l/ferrodo.svg)](#license)

<img src="docs/demo/demo.gif" alt="ferrodo demo: adding tasks with a project, tag, priority, due date, subtask, note and repeat, then listing, showing, completing and undoing">

[Install](#install) · [Quick start](#quick-start) · [Usage](#usage) · [Configuration](#configuration)

</div>

## Features

- **One-line quick add**: `fdo add Fix login bug @work +backend p:h due:fri` sets the project,
  tag, priority and due date in one go.
- **Natural dates**: `today`, `tomorrow`, `fri`, `+3d`, `+2w` or `2026-10-20`.
- **Repeating tasks and subtasks**: `every:week`, `every:mon,thu`, `--parent 3`.
- **Views and filters**: today, upcoming, inbox, done; combine words like `@work +bug by:fri`.
- **Undo**: `fdo undo` steps back through your changes, again and again.
- **Backups and moving machines**: export to one JSON file, import to merge or replace.
- **Scriptable**: `--json` on every listing.
- **Shell completions and a man page** for bash, zsh, fish and elvish.

## Install

The command is `fdo`. It runs on Linux (x86_64 and arm64), including WSL 2. On arm64 the prebuilt
binary needs Ubuntu 22.04, Debian 12 or another system at least that new; on older ones, install
from source.

**Installer** (no Rust needed): downloads the right prebuilt binary, checks its SHA-256, and puts
`fdo` in `~/.local/bin`.

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/Anistus-H/ferrodo/releases/latest/download/ferrodo-installer.sh | sh
```

**With cargo-binstall** (the same prebuilt binary):

```sh
cargo binstall ferrodo
```

**From source** (Rust 1.89 or newer):

```sh
cargo install ferrodo --locked
```

The [release page](https://github.com/Anistus-H/ferrodo/releases/latest) also has the archives
(with the man page and shell completions) and their SHA-256 checksums.

<details>
<summary><b>What the installer changes</b></summary>

If `~/.local/bin` isn't on your `PATH` yet, the installer adds it through your shell startup files
(`~/.profile`, `~/.bashrc`, `~/.zshrc`, and fish's `conf.d`). To skip that, run the last part as
`| FERRODO_NO_MODIFY_PATH=1 sh`.

</details>

<details>
<summary><b>Uninstall</b></summary>

Delete `~/.local/bin/fdo` (or run `cargo uninstall ferrodo`). If you used the installer, also:

1. Delete the line `. "$HOME/.config/ferrodo/env.sh"` from `~/.profile`, `~/.bashrc` and
   `~/.zshrc` (and `~/.bash_profile` or `~/.zshenv` if you have them). Do this **before** step 3,
   or those shells will print an error every time they start.
2. Delete `~/.config/fish/conf.d/ferrodo.env.fish`.
3. Delete `env.sh`, `env.fish` and `ferrodo-receipt.json` from `~/.config/ferrodo/` (the folder
   also holds your config file, if you made one).

Your tasks stay in `~/.local/share/ferrodo/` until you delete that folder too.

</details>

## Quick start

```sh
fdo add Buy milk due:today             # add a task
fdo add Write tests @work due:tomorrow
fdo today                              # what's due today or overdue
fdo done 2                             # complete task 2
fdo undo                               # changed your mind
```

Every task gets a short number (`1`, `2`, …) to refer to it. Numbers are never reused.

## Usage

### Adding tasks

`fdo add` reads a task from plain words. These words have a meaning; every other word is part of
the title:

| Word | Meaning |
|---|---|
| `@work` | the project (one per task) |
| `+backend` | a tag (any number) |
| `p:high`, `p:med`, `p:low` (or `p:h`, `p:m`, `p:l`) | the priority |
| `due:fri` | the due date: `today`, `tomorrow`, `mon`…`sun` (the next one), `+3d`, `+2w`, `+1m`, `+1y`, or `2026-10-20` |
| `every:week` | repeat once done: `day`, `week`, `month`, `year`, `2w`, `weekday`, or days like `mon,thu` |
| `\@home` | a backslash keeps a word as it is, in the title |

```sh
fdo add Water plants every:3d          # due today, then every 3 days after it's done
fdo add unit tests --parent 3          # a subtask of task 3
fdo add Plan trip --note "Check train times first"
```

A repeating task without `due:` starts today (or on the first matching day). Completing it creates
the next one.

### Listing and filtering

| Command | Shows |
|---|---|
| `fdo list` (or `ls`) | all open tasks |
| `fdo today` | open tasks due today or earlier |
| `fdo upcoming` | open tasks due after today, grouped by date |
| `fdo inbox` | open tasks with no project |
| `fdo list --view done` | completed tasks |
| `fdo show 1` | one task in full, with its subtasks and notes |
| `fdo projects`, `fdo tags` | projects and tags with open tasks, and how many |

Every listing takes filter words; a task is listed when it matches all of them:

```sh
fdo list @work +bug by:fri
fdo today --json                       # JSON for scripts (every listing and show have --json)
```

<details>
<summary><b>All filter words</b></summary>

| Filter | Matches |
|---|---|
| `login` | the title or notes contain the text (case ignored) |
| `@work`, `@none` | in that project, or in none |
| `+bug`, `-old` | has the tag, or doesn't |
| `p:high` … `p:none` | that priority, or none |
| `due:fri`, `due:overdue`, `due:none` | due on that day, before today, or with no due date |
| `by:fri`, `by:week` | due on or before that day (`by:week` is `by:+7d`; overdue tasks included) |
| `is:open`, `is:done`, `is:all` | open, done or both |

</details>

### Changing tasks

```sh
fdo edit 1 p:m due:mon +urgent -old    # change fields; -tag removes a tag
fdo edit 1 @none due:none              # none clears a field
fdo edit 2 --title "Buy oat milk"
fdo note 1                             # write the notes in your editor
fdo done 1 2                           # complete several tasks at once
fdo done 3 --force                     # a parent and its open subtasks
fdo reopen 1
fdo delete 2                           # or rm; undo brings it back
fdo project rename work job            # rename (or merge into an existing name)
fdo tag rename urgent important
fdo undo                               # undo the last change, again and again
```

The editor is `general.editor` from the config file, else `$VISUAL`, else `$EDITOR`, else `nano`
or `vi`.

### Backups and moving to another machine

```sh
fdo export -o backup.json              # everything, as one JSON file
fdo export --include-deleted -o full.json
fdo import backup.json                 # merge into this list: the newer edit of each task wins
fdo import backup.json --replace --yes # make the list exactly the file
ssh old-machine fdo export | fdo import -
```

An import is checked completely before anything changes, and one `fdo undo` reverses it.

## Configuration

ferrodo works without a config file. To change a setting:

```sh
fdo config init                        # write a commented config file with the defaults
fdo config path                        # where the config file and the database are
fdo config check                       # check the file; every mistake with its line and column
```

<details>
<summary><b>All settings and environment variables</b></summary>

The settings, in `~/.config/ferrodo/config.toml`:

```toml
[general]
auto_complete_parent = false   # complete a parent when its last subtask is done
editor = ""                    # e.g. "nano" or "code --wait"
undo_depth = 100               # how far fdo undo can go back (1 to 10000)

[ui]
date_format = "%b %d"          # strftime format for dates, e.g. "%d/%m"
show_done_subtasks = true      # list done subtasks under their parent
```

`--db` / `FERRODO_DB` and `--config` / `FERRODO_CONFIG` point fdo at another database or config
file. `NO_COLOR` turns colors off.

</details>

## Shell completions and the man page

The release archives include both; the installer and cargo don't install them, so generate them
as below. Once the page is installed, `man fdo` covers every command, the quick-add and filter
words, files, environment variables and exit codes.

<details>
<summary><b>Generate them yourself</b></summary>

```sh
mkdir -p ~/.local/share/bash-completion/completions
fdo completions bash > ~/.local/share/bash-completion/completions/fdo
mkdir -p ~/.zfunc   # zsh: add fpath=(~/.zfunc $fpath) before compinit in ~/.zshrc
fdo completions zsh > ~/.zfunc/_fdo
mkdir -p ~/.config/fish/completions
fdo completions fish > ~/.config/fish/completions/fdo.fish
mkdir -p ~/.local/share/man/man1 && fdo man > ~/.local/share/man/man1/fdo.1
```

`fdo completions elvish` prints the Elvish script.

</details>

## Where your data lives

Everything is in one SQLite database, `~/.local/share/ferrodo/ferrodo.db` (or under
`$XDG_DATA_HOME`). Before a newer fdo upgrades its format, it saves a copy next to it as
`ferrodo.db.bak-v<N>`.

> **On WSL**, keep the database on the Linux side (the default), not under `/mnt/c/…`: SQLite's
> locking is unreliable on Windows drives, and fdo warns if it's there.

## Status

The command line is complete. A full-screen terminal UI is planned for 0.2.0. See the
[changelog](CHANGELOG.md) for what each release changed.

## Contributing

Bug reports and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). To report a
security problem privately, see [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
