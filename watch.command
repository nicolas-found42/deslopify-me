#!/bin/zsh
# Double-click or `open watch.command`: deslopifies the text on the clipboard (or a file you pass) in the app, in a new Ghostty window.
# zsh, so ~/.zshenv exports the provider keys. --copy puts the result back on the clipboard when the run ends.
cd "$(dirname "$0")"
in="${1:-$(mktemp -t deslop-in)}"
[ -z "$1" ] && pbpaste > "$in"
exec uv run --quiet deslop.py "$in" --tui --copy
