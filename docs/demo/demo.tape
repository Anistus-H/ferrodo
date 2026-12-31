# The demo GIF in the README. Re-record with scripts/record-demo.sh.
# https://github.com/charmbracelet/vhs

Output docs/demo/demo.gif

Set Shell bash
Set FontSize 18
Set Width 860
Set Height 510
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 75ms
Set WindowBar Colorful
Set BorderRadius 10
Set Margin 16
Set MarginFill "#45475a"

# A fresh home folder (default config, an empty database), a mauve ❯ prompt, and a
# fixed clock (FERRODO_NOW, Monday 12 October 2026) so re-recordings show the same dates.
Hide
Type `export LANG=C.UTF-8 HOME=/tmp/fdo-demo PATH=/vhs/target/release:$PATH TZ=UTC FERRODO_NOW=2026-10-12T10:00:00Z`
Enter
Type `PS1=$'\[\e[1;38;2;203;166;247m\]\xe2\x9d\xaf\[\e[0m\] ' && mkdir -p $HOME && cd $HOME && clear`
Enter
Show

Type "fdo add Fix login bug @work +backend p:h due:fri"
Enter
Sleep 600ms
Type `fdo add Write tests @work due:tomorrow --note "Cover edge cases"`
Enter
Sleep 600ms
Type "fdo add unit tests --parent 2"
Enter
Sleep 600ms
Type "fdo add Water plants every:week due:today"
Enter
Sleep 1s

Type "fdo list"
Enter
Sleep 3s

Hide
Type "clear"
Enter
Show

Type "fdo show 2"
Enter
Sleep 3s

Type "fdo done 4"
Enter
Sleep 2s

Type "fdo undo"
Enter
Sleep 3s
