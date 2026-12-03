# Deslop the clipboard

Edit text from the clipboard, then copy the result back. Follow the [app setup](../quick-start/app.md) before running the command.

## Use the terminal app

```sh
deslop
```

Paste the clipboard into the text box, choose your writer team, then select **Start run**. When the run ends, press [**c**](../reference/keys.md#run-copy) to copy the best text. The run folder also keeps a copy of the input and result.

## Run it on a file

```sh
deslop draft.md --tui --copy
```

[`--tui`](../reference/cli.md#--tui) opens the run screen. [`--copy`](../reference/cli.md#--copy) copies the result to the clipboard when the run ends.

## From any shell, without the app

[Quick start: the CLI](../quick-start/cli.md#pipe-text-through-it) shows how to pipe the clipboard through deslopify-me on macOS.
