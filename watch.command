#!/bin/zsh
# Open Studio with a text file, or double-click to start with the clipboard.
if (( $# > 1 )); then
    print -u2 'Usage: watch.command [FILE]'
    exit 2
fi
draft=''
if (( $# == 1 )); then
    draft="${1:a}"
fi

cd -- "${0:A:h}" || exit $?
build_dir="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --quiet --locked --bin deslop --target-dir "$build_dir" || exit $?
studio="$build_dir/debug/deslop"
if [[ -n "$draft" ]]; then
    exec "$studio" --open "$draft"
fi

draft=$(mktemp -t deslop-draft) || exit $?
trap 'rm -f -- "$draft"' EXIT
pbpaste > "$draft" || exit $?
"$studio" --open "$draft"
