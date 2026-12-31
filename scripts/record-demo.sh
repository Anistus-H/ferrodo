#!/bin/sh
# Re-record docs/demo/demo.gif from docs/demo/demo.tape.
#
# Builds fdo from the current code, then renders the tape with VHS inside Charm's
# official Docker image, so nothing needs installing besides Docker:
#   docker pull ghcr.io/charmbracelet/vhs
# The recording uses a throwaway home folder inside the container, never your tasks.
set -eu
cd "$(dirname "$0")/.."

cargo build --release --locked --quiet

docker run --rm \
    -u "$(id -u):$(id -g)" \
    -e HOME=/tmp \
    -v "$PWD":/vhs \
    ghcr.io/charmbracelet/vhs docs/demo/demo.tape

ls -lh docs/demo/demo.gif
