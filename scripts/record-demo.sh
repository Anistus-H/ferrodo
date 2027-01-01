#!/bin/sh
# Re-record the README's GIFs: docs/demo/demo.gif from docs/demo/demo.tape (the
# command line) and docs/demo/tui.gif from docs/demo/tui.tape (the TUI).
#
# Builds fdo from the current code, then renders the tape with VHS inside Charm's
# official Docker image, so nothing needs installing besides Docker:
#   docker pull ghcr.io/charmbracelet/vhs
# The recording uses a throwaway home folder inside the container, never your tasks.
set -eu
cd "$(dirname "$0")/.."

# The tape runs /vhs/target/release/fdo, so build exactly there (ignoring CARGO_TARGET_DIR).
cargo build --release --locked --quiet --target-dir target

vhs() {
    docker run --rm \
        -u "$(id -u):$(id -g)" \
        -e HOME=/tmp \
        -v "$PWD":/vhs \
        "$@"
}

# VHS records failing commands without failing itself, so check fdo runs in the
# container first rather than overwrite the GIF with "command not found".
if ! vhs --entrypoint /vhs/target/release/fdo ghcr.io/charmbracelet/vhs --version >/dev/null; then
    echo "record-demo: fdo doesn't run inside the VHS container; GIF left unchanged" >&2
    exit 1
fi

vhs ghcr.io/charmbracelet/vhs docs/demo/demo.tape
vhs ghcr.io/charmbracelet/vhs docs/demo/tui.tape

ls -lh docs/demo/demo.gif docs/demo/tui.gif
