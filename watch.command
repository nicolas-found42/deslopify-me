#!/bin/zsh
# Double-click or `open watch.command`: deslopifies the text on the clipboard (or a file you pass) in the terminal that opens this script.
# zsh, so ~/.zshenv exports the provider keys. --copy puts the result back on the clipboard when the run ends.
cd "$(dirname "$0")"
in="${1:-$(mktemp -t deslop-in)}"
[ -z "$1" ] && pbpaste > "$in"
build_dir="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --quiet --locked --bin deslop --target-dir "$build_dir" || exit $?
exec "$build_dir/debug/deslop" "$in" --tui --copy
