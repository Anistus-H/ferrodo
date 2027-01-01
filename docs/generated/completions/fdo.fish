# Print an optspec for argparse to handle cmd's options that are independent of any subcommand.
function __fish_fdo_global_optspecs
    string join \n db= config= q/quiet color= h/help V/version
end

function __fish_fdo_needs_command
    # Figure out if the current invocation already has a command.
    set -l cmd (commandline -opc)
    set -e cmd[1]
    argparse -s (__fish_fdo_global_optspecs) -- $cmd 2>/dev/null
    or return
    if set -q argv[1]
        # Also print the command, so this can be used to figure out what it is.
        echo $argv[1]
        return 1
    end
    return 0
end

function __fish_fdo_using_subcommand
    set -l cmd (__fish_fdo_needs_command)
    test -z "$cmd"
    and return 1
    contains -- $cmd[1] $argv
end

complete -c fdo -n "__fish_fdo_needs_command" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_needs_command" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_needs_command" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_needs_command" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_needs_command" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_needs_command" -s V -l version -d 'Print version'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "add" -d 'Add a task, e.g. fdo add Fix login bug @work +backend p:h due:fri'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "note" -d 'Write a task\'s notes in your editor (edit --edit-note)'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "edit" -d 'Change a task, e.g. fdo edit 12 p:h due:fri +urgent -old @work'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "done" -d 'Mark tasks as done'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "reopen" -d 'Mark done tasks as open again'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "delete" -d 'Delete tasks'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "rm" -d 'Delete tasks'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "list" -d 'List tasks'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "ls" -d 'List tasks'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "today" -d 'List open tasks due today or earlier (list --view today)'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "upcoming" -d 'List open tasks due after today, by date (list --view upcoming)'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "inbox" -d 'List open top-level tasks with no project (list --view inbox)'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "show" -d 'Show one task in full: fields, subtasks and notes'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "projects" -d 'List projects with open tasks, and how many'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "tags" -d 'List tags with open tasks, and how many'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "project" -d 'Rename projects'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "tag" -d 'Rename tags'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "undo" -d 'Undo the last change'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "export" -d 'Write every task and project as JSON, e.g. for a backup'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "import" -d 'Read an export file into the list (newer edits win), or replace the list with it (--replace --yes)'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "completions" -d 'Print a shell completion script, e.g. fdo completions bash > ~/.local/share/bash-completion/completions/fdo'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "man" -d 'Print the man page (roff), e.g. fdo man > ~/.local/share/man/man1/fdo.1'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "tui" -d 'Open the full-screen TUI (also plain fdo)'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "config" -d 'Show, create, edit or check the config file'
complete -c fdo -n "__fish_fdo_needs_command" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand add" -l parent -d 'Make it a subtask of this task' -r
complete -c fdo -n "__fish_fdo_using_subcommand add" -l note -d 'The task\'s notes' -r
complete -c fdo -n "__fish_fdo_using_subcommand add" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand add" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand add" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand add" -l edit-note -d 'Write the notes in your editor (general.editor, $VISUAL or $EDITOR)'
complete -c fdo -n "__fish_fdo_using_subcommand add" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand add" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand note" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand note" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand note" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand note" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand note" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l title -d 'A new title' -r
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l note -d 'New notes (empty clears them)' -r
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l parent -d 'Make it a subtask of this task' -r
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l edit-note -d 'Write the notes in your editor (general.editor, $VISUAL or $EDITOR)'
complete -c fdo -n "__fish_fdo_using_subcommand edit" -l no-parent -d 'Make a subtask a top-level task'
complete -c fdo -n "__fish_fdo_using_subcommand edit" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand edit" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand done" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand done" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand done" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand done" -l force -d 'Also complete the tasks\' open subtasks'
complete -c fdo -n "__fish_fdo_using_subcommand done" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand done" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand reopen" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand reopen" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand reopen" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand reopen" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand reopen" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand delete" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand delete" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand delete" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand delete" -l force -d 'Also delete the tasks\' subtasks'
complete -c fdo -n "__fish_fdo_using_subcommand delete" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand delete" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand rm" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand rm" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand rm" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand rm" -l force -d 'Also delete the tasks\' subtasks'
complete -c fdo -n "__fish_fdo_using_subcommand rm" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand rm" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand list" -l view -d 'Which view to list' -r -f -a "today\t''
upcoming\t''
inbox\t''
all\t''
done\t''"
complete -c fdo -n "__fish_fdo_using_subcommand list" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand list" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand list" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand list" -l json -d 'Print JSON instead of a table'
complete -c fdo -n "__fish_fdo_using_subcommand list" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand list" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand ls" -l view -d 'Which view to list' -r -f -a "today\t''
upcoming\t''
inbox\t''
all\t''
done\t''"
complete -c fdo -n "__fish_fdo_using_subcommand ls" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand ls" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand ls" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand ls" -l json -d 'Print JSON instead of a table'
complete -c fdo -n "__fish_fdo_using_subcommand ls" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand ls" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand today" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand today" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand today" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand today" -l json -d 'Print JSON instead of a table'
complete -c fdo -n "__fish_fdo_using_subcommand today" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand today" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand upcoming" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand upcoming" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand upcoming" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand upcoming" -l json -d 'Print JSON instead of a table'
complete -c fdo -n "__fish_fdo_using_subcommand upcoming" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand upcoming" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand inbox" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand inbox" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand inbox" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand inbox" -l json -d 'Print JSON instead of a table'
complete -c fdo -n "__fish_fdo_using_subcommand inbox" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand inbox" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand show" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand show" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand show" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand show" -l json -d 'Print JSON'
complete -c fdo -n "__fish_fdo_using_subcommand show" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand show" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand projects" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand projects" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand projects" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand projects" -l json -d 'Print JSON'
complete -c fdo -n "__fish_fdo_using_subcommand projects" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand projects" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand tags" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tags" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tags" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand tags" -l json -d 'Print JSON'
complete -c fdo -n "__fish_fdo_using_subcommand tags" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand tags" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -f -a "rename" -d 'Rename it; if NEW already exists, the two are merged (undoable)'
complete -c fdo -n "__fish_fdo_using_subcommand project; and not __fish_seen_subcommand_from rename help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from rename" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from rename" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from rename" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from rename" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from rename" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from help" -f -a "rename" -d 'Rename it; if NEW already exists, the two are merged (undoable)'
complete -c fdo -n "__fish_fdo_using_subcommand project; and __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -f -a "rename" -d 'Rename it; if NEW already exists, the two are merged (undoable)'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and not __fish_seen_subcommand_from rename help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from rename" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from rename" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from rename" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from rename" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from rename" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from help" -f -a "rename" -d 'Rename it; if NEW already exists, the two are merged (undoable)'
complete -c fdo -n "__fish_fdo_using_subcommand tag; and __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand undo" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand undo" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand undo" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand undo" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand undo" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand export" -s o -l output -d 'Write to this file instead of stdout (replacing it)' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand export" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand export" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand export" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand export" -l include-deleted -d 'Include deleted tasks and projects'
complete -c fdo -n "__fish_fdo_using_subcommand export" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand export" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand import" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand import" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand import" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand import" -l replace -d 'Make the list exactly the file: everything else is deleted'
complete -c fdo -n "__fish_fdo_using_subcommand import" -l yes -d 'Confirm --replace'
complete -c fdo -n "__fish_fdo_using_subcommand import" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand import" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand completions" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand completions" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand completions" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand completions" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand completions" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand man" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand man" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand man" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand man" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand man" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand tui" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tui" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand tui" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand tui" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand tui" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -f -a "path" -d 'Show where the config file and the database are'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -f -a "init" -d 'Write a commented config file with the defaults'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -f -a "check" -d 'Check the config file and list every problem'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -f -a "edit" -d 'Open the config file in your editor (writing it first if missing), then check it'
complete -c fdo -n "__fish_fdo_using_subcommand config; and not __fish_seen_subcommand_from path init check edit help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from path" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from path" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from path" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from path" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from path" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from init" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from init" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from init" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from init" -l force -d 'Replace the file if it exists'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from init" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from init" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from check" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from check" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from check" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from check" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from check" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from edit" -l db -d 'The database file [env: FERRODO_DB] [default: ~/.local/share/ferrodo/ferrodo.db]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from edit" -l config -d 'The config file [env: FERRODO_CONFIG] [default: $XDG_CONFIG_HOME/ferrodo/config.toml]' -r -F
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from edit" -l color -d 'Color the output: auto (when printing to a terminal and NO_COLOR is unset), always, never' -r -f -a "auto\t''
always\t''
never\t''"
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from edit" -s q -l quiet -d 'Don\'t print success messages or notes (errors and warnings still print)'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from edit" -s h -l help -d 'Print help'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from help" -f -a "path" -d 'Show where the config file and the database are'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from help" -f -a "init" -d 'Write a commented config file with the defaults'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from help" -f -a "check" -d 'Check the config file and list every problem'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from help" -f -a "edit" -d 'Open the config file in your editor (writing it first if missing), then check it'
complete -c fdo -n "__fish_fdo_using_subcommand config; and __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "add" -d 'Add a task, e.g. fdo add Fix login bug @work +backend p:h due:fri'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "note" -d 'Write a task\'s notes in your editor (edit --edit-note)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "edit" -d 'Change a task, e.g. fdo edit 12 p:h due:fri +urgent -old @work'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "done" -d 'Mark tasks as done'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "reopen" -d 'Mark done tasks as open again'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "delete" -d 'Delete tasks'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "list" -d 'List tasks'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "today" -d 'List open tasks due today or earlier (list --view today)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "upcoming" -d 'List open tasks due after today, by date (list --view upcoming)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "inbox" -d 'List open top-level tasks with no project (list --view inbox)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "show" -d 'Show one task in full: fields, subtasks and notes'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "projects" -d 'List projects with open tasks, and how many'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "tags" -d 'List tags with open tasks, and how many'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "project" -d 'Rename projects'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "tag" -d 'Rename tags'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "undo" -d 'Undo the last change'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "export" -d 'Write every task and project as JSON, e.g. for a backup'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "import" -d 'Read an export file into the list (newer edits win), or replace the list with it (--replace --yes)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "completions" -d 'Print a shell completion script, e.g. fdo completions bash > ~/.local/share/bash-completion/completions/fdo'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "man" -d 'Print the man page (roff), e.g. fdo man > ~/.local/share/man/man1/fdo.1'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "tui" -d 'Open the full-screen TUI (also plain fdo)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "config" -d 'Show, create, edit or check the config file'
complete -c fdo -n "__fish_fdo_using_subcommand help; and not __fish_seen_subcommand_from add note edit done reopen delete list today upcoming inbox show projects tags project tag undo export import completions man tui config help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and __fish_seen_subcommand_from project" -f -a "rename" -d 'Rename it; if NEW already exists, the two are merged (undoable)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and __fish_seen_subcommand_from tag" -f -a "rename" -d 'Rename it; if NEW already exists, the two are merged (undoable)'
complete -c fdo -n "__fish_fdo_using_subcommand help; and __fish_seen_subcommand_from config" -f -a "path" -d 'Show where the config file and the database are'
complete -c fdo -n "__fish_fdo_using_subcommand help; and __fish_seen_subcommand_from config" -f -a "init" -d 'Write a commented config file with the defaults'
complete -c fdo -n "__fish_fdo_using_subcommand help; and __fish_seen_subcommand_from config" -f -a "check" -d 'Check the config file and list every problem'
complete -c fdo -n "__fish_fdo_using_subcommand help; and __fish_seen_subcommand_from config" -f -a "edit" -d 'Open the config file in your editor (writing it first if missing), then check it'
