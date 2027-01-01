#!/bin/sh
# The "editor" for the TUI demo (docs/demo/tui.tape): each time the TUI opens the
# config with ,, it writes the next theme into it, as a person would, so the
# recording shows the TUI switching themes live.
count="$HOME/.demo-theme"
n=$(($(cat "$count" 2>/dev/null || echo 0) + 1))
echo "$n" > "$count"
case "$n" in
    1) theme=ferrodo-light ;;
    2) theme=catppuccin-mocha ;;
    3) theme=tokyo-night ;;
    *) theme=ferrodo-dark ;;
esac
printf '[ui]\ntheme = "%s"\n' "$theme" > "$1"
