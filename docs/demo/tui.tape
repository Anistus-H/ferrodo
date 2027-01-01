# The TUI GIF in the README. Re-record with scripts/record-demo.sh.
# https://github.com/charmbracelet/vhs

Output docs/demo/tui.gif

Set Shell bash
Set FontSize 16
Set Width 1240
Set Height 680
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 130ms
Set WindowBar Colorful
Set BorderRadius 10
Set Margin 16
Set MarginFill "#45475a"

# A fresh home folder, 24-bit colour, a fixed clock (Monday 12 October 2026), a few tasks
# (one of them done), and docs/demo/next-theme.sh as the editor for ,, (it switches themes).
Hide
Type `export LANG=C.UTF-8 HOME=/tmp/fdo-tui COLORTERM=truecolor PATH=/vhs/target/release:$PATH TZ=UTC FERRODO_NOW=2026-10-12T10:00:00Z EDITOR=/vhs/docs/demo/next-theme.sh VISUAL=/vhs/docs/demo/next-theme.sh`
Enter
Type `mkdir -p $HOME && cd $HOME`
Enter
Type `fdo -q add Fix login bug @work +backend p:h due:2026-10-09 && fdo -q add Write tests @work due:today --note "Cover the edge cases" && fdo -q add unit --parent 2 && fdo -q add integration --parent 2 && fdo -q add Pay rent @home due:2026-10-15 every:month && fdo -q add Book flights @travel +trip due:2026-10-14 && fdo -q add Buy milk && fdo -q add Renew passport @home && fdo -q done 3 8`
Enter
Type "clear"
Enter
Show

Type "fdo"
Sleep 1s
Enter
Sleep 2s

# Move down the list, then look at all tasks, grouped by project, with done ones.
Type "j"
Sleep 800ms
Type "j"
Sleep 1s
Type "4"
Sleep 1.2s
Type "o"
Sleep 1.2s
Type "."
Sleep 1.5s

# Add a task, then complete it.
Type "a"
Sleep 600ms
Type "Call the bank p:m due:tomorrow"
Sleep 1s
Enter
Sleep 1.5s
Type "x"
Sleep 1.5s
Type "u"
Sleep 1.2s

# Search, then clear it.
Type "/"
Sleep 400ms
Type "@work"
Sleep 1.5s
Enter
Sleep 800ms
Escape
Sleep 1s

# ,, opens the config in the editor and applies it on return: four themes.
Type ",,"
Sleep 1.8s
Type ",,"
Sleep 1.8s
Type ",,"
Sleep 1.8s

# The keys.
Type "?"
Sleep 2.5s
Type "G"
Sleep 2s
Escape
Sleep 600ms
Type "q"
Sleep 500ms
