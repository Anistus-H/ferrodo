
use builtin;
use str;

set edit:completion:arg-completer[fdo] = {|@words|
    fn spaces {|n|
        builtin:repeat $n ' ' | str:join ''
    }
    fn cand {|text desc|
        edit:complex-candidate $text &display=$text' '(spaces (- 14 (wcswidth $text)))$desc
    }
    var command = 'fdo'
    for word $words[1..-1] {
        if (str:has-prefix $word '-') {
            break
        }
        set command = $command';'$word
    }
    var completions = [
        &'fdo'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
            cand -V 'Print version'
            cand --version 'Print version'
            cand add 'Add a task, e.g. fdo add Fix login bug @work +backend p:h due:fri'
            cand note 'Write a task''s notes in your editor (edit --edit-note)'
            cand edit 'Change a task, e.g. fdo edit 12 p:h due:fri +urgent -old @work'
            cand done 'Mark tasks as done'
            cand reopen 'Mark done tasks as open again'
            cand delete 'Delete tasks'
            cand rm 'Delete tasks'
            cand list 'List tasks'
            cand ls 'List tasks'
            cand today 'List open tasks due today or earlier (list --view today)'
            cand upcoming 'List open tasks due after today, by date (list --view upcoming)'
            cand inbox 'List open top-level tasks with no project (list --view inbox)'
            cand show 'Show one task in full: fields, subtasks and notes'
            cand projects 'List projects with open tasks, and how many'
            cand tags 'List tags with open tasks, and how many'
            cand project 'Rename projects'
            cand tag 'Rename tags'
            cand undo 'Undo the last change'
            cand export 'Write every task and project as JSON, e.g. for a backup'
            cand import 'Read an export file into the list (newer edits win), or replace the list with it (--replace --yes)'
            cand completions 'Print a shell completion script, e.g. fdo completions bash > ~/.local/share/bash-completion/completions/fdo'
            cand man 'Print the man page (roff), e.g. fdo man > ~/.local/share/man/man1/fdo.1'
            cand tui 'Open the full-screen TUI (also plain fdo)'
            cand config 'Show, create, edit or check the config file'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;add'= {
            cand --parent 'Make it a subtask of this task'
            cand --note 'The task''s notes'
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --edit-note 'Write the notes in your editor (general.editor, $VISUAL or $EDITOR)'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;note'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;edit'= {
            cand --title 'A new title'
            cand --note 'New notes (empty clears them)'
            cand --parent 'Make it a subtask of this task'
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --edit-note 'Write the notes in your editor (general.editor, $VISUAL or $EDITOR)'
            cand --no-parent 'Make a subtask a top-level task'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;done'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --force 'Also complete the tasks'' open subtasks'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;reopen'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;delete'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --force 'Also delete the tasks'' subtasks'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;rm'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --force 'Also delete the tasks'' subtasks'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;list'= {
            cand --view 'Which view to list'
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON instead of a table'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;ls'= {
            cand --view 'Which view to list'
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON instead of a table'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;today'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON instead of a table'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;upcoming'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON instead of a table'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;inbox'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON instead of a table'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;show'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;projects'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;tags'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --json 'Print JSON'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;project'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
            cand rename 'Rename it; if NEW already exists, the two are merged (undoable)'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;project;rename'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;project;help'= {
            cand rename 'Rename it; if NEW already exists, the two are merged (undoable)'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;project;help;rename'= {
        }
        &'fdo;project;help;help'= {
        }
        &'fdo;tag'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
            cand rename 'Rename it; if NEW already exists, the two are merged (undoable)'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;tag;rename'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;tag;help'= {
            cand rename 'Rename it; if NEW already exists, the two are merged (undoable)'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;tag;help;rename'= {
        }
        &'fdo;tag;help;help'= {
        }
        &'fdo;undo'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;export'= {
            cand -o 'Write to this file instead of stdout (replacing it)'
            cand --output 'Write to this file instead of stdout (replacing it)'
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --include-deleted 'Include deleted tasks and projects'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;import'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --replace 'Make the list exactly the file: everything else is deleted'
            cand --yes 'Confirm --replace'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;completions'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;man'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;tui'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;config'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
            cand path 'Show where the config file and the database are'
            cand init 'Write a commented config file with the defaults'
            cand check 'Check the config file and list every problem'
            cand edit 'Open the config file in your editor (writing it first if missing), then check it'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;config;path'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;config;init'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand --force 'Replace the file if it exists'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;config;check'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;config;edit'= {
            cand --db 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]'
            cand --config 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]'
            cand --color 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never'
            cand -q 'Don''t print success messages or notes (errors and warnings still print)'
            cand --quiet 'Don''t print success messages or notes (errors and warnings still print)'
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'fdo;config;help'= {
            cand path 'Show where the config file and the database are'
            cand init 'Write a commented config file with the defaults'
            cand check 'Check the config file and list every problem'
            cand edit 'Open the config file in your editor (writing it first if missing), then check it'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;config;help;path'= {
        }
        &'fdo;config;help;init'= {
        }
        &'fdo;config;help;check'= {
        }
        &'fdo;config;help;edit'= {
        }
        &'fdo;config;help;help'= {
        }
        &'fdo;help'= {
            cand add 'Add a task, e.g. fdo add Fix login bug @work +backend p:h due:fri'
            cand note 'Write a task''s notes in your editor (edit --edit-note)'
            cand edit 'Change a task, e.g. fdo edit 12 p:h due:fri +urgent -old @work'
            cand done 'Mark tasks as done'
            cand reopen 'Mark done tasks as open again'
            cand delete 'Delete tasks'
            cand list 'List tasks'
            cand today 'List open tasks due today or earlier (list --view today)'
            cand upcoming 'List open tasks due after today, by date (list --view upcoming)'
            cand inbox 'List open top-level tasks with no project (list --view inbox)'
            cand show 'Show one task in full: fields, subtasks and notes'
            cand projects 'List projects with open tasks, and how many'
            cand tags 'List tags with open tasks, and how many'
            cand project 'Rename projects'
            cand tag 'Rename tags'
            cand undo 'Undo the last change'
            cand export 'Write every task and project as JSON, e.g. for a backup'
            cand import 'Read an export file into the list (newer edits win), or replace the list with it (--replace --yes)'
            cand completions 'Print a shell completion script, e.g. fdo completions bash > ~/.local/share/bash-completion/completions/fdo'
            cand man 'Print the man page (roff), e.g. fdo man > ~/.local/share/man/man1/fdo.1'
            cand tui 'Open the full-screen TUI (also plain fdo)'
            cand config 'Show, create, edit or check the config file'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'fdo;help;add'= {
        }
        &'fdo;help;note'= {
        }
        &'fdo;help;edit'= {
        }
        &'fdo;help;done'= {
        }
        &'fdo;help;reopen'= {
        }
        &'fdo;help;delete'= {
        }
        &'fdo;help;list'= {
        }
        &'fdo;help;today'= {
        }
        &'fdo;help;upcoming'= {
        }
        &'fdo;help;inbox'= {
        }
        &'fdo;help;show'= {
        }
        &'fdo;help;projects'= {
        }
        &'fdo;help;tags'= {
        }
        &'fdo;help;project'= {
            cand rename 'Rename it; if NEW already exists, the two are merged (undoable)'
        }
        &'fdo;help;project;rename'= {
        }
        &'fdo;help;tag'= {
            cand rename 'Rename it; if NEW already exists, the two are merged (undoable)'
        }
        &'fdo;help;tag;rename'= {
        }
        &'fdo;help;undo'= {
        }
        &'fdo;help;export'= {
        }
        &'fdo;help;import'= {
        }
        &'fdo;help;completions'= {
        }
        &'fdo;help;man'= {
        }
        &'fdo;help;tui'= {
        }
        &'fdo;help;config'= {
            cand path 'Show where the config file and the database are'
            cand init 'Write a commented config file with the defaults'
            cand check 'Check the config file and list every problem'
            cand edit 'Open the config file in your editor (writing it first if missing), then check it'
        }
        &'fdo;help;config;path'= {
        }
        &'fdo;help;config;init'= {
        }
        &'fdo;help;config;check'= {
        }
        &'fdo;help;config;edit'= {
        }
        &'fdo;help;help'= {
        }
    ]
    $completions[$command]
}
