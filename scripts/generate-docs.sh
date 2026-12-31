#!/bin/sh
# Regenerates the man page and the shell completion scripts in
# docs/generated/ from the current `fdo` (run it after changing commands or
# help texts; a test fails while they're out of date).
set -eu
cd "$(dirname "$0")/.."
out=docs/generated
mkdir -p "$out/completions"
fdo() { cargo run --quiet -- "$@"; }
fdo man > "$out/fdo.1"
fdo completions bash > "$out/completions/fdo.bash"
fdo completions zsh > "$out/completions/_fdo"
fdo completions fish > "$out/completions/fdo.fish"
fdo completions elvish > "$out/completions/fdo.elv"
echo "updated $out"
