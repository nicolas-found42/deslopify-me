#!/bin/zsh
# Double-click or `open watch.command`: deslopifies the text on the clipboard (or a file you pass) in a live TUI.
# zsh, so ~/.zshenv exports the OpenRouter key. The result is copied back to the clipboard when the run ends.
cd "$(dirname "$0")"
in="${1:-$(mktemp -t deslop-in)}"
[ -z "$1" ] && pbpaste > "$in"
out="$(mktemp -t deslop-out)"
uv run --quiet deslop.py "$in" --tui -o "$out" && pbcopy < "$out"
