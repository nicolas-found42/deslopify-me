# Deslop the clipboard

The end result: double-click a file in Finder, and the text on the clipboard comes back edited.

This guide assumes [Quick start: the app](../quick-start/app.md). It needs macOS and Ghostty.

## Run the clipboard script

```sh
./watch.command
```

`watch.command` saves the clipboard to a temporary file and opens the app on it, running at once in a new Ghostty window. When the run ends, it copies the result back to the clipboard with [`--copy`](../reference/cli.md#--copy). Double-clicking `watch.command` in Finder does the same.

## Run it on a file

```sh
./watch.command draft.md
```

## From any shell, without the app

[Quick start: the CLI](../quick-start/cli.md#pipe-text-through-it) pipes the clipboard through deslopify-me.
