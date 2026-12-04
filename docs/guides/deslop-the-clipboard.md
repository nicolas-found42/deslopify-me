# Deslop the clipboard

Edit text from the clipboard, then copy the result back. Follow the [app setup](../quick-start/app.md) before running the command.

## Use the app

```sh
deslop
```

Paste the clipboard into **Your text**, choose your helpers, then select **Start**. When the run ends, choose **Copy result** or press [**⌘⇧C**](../reference/keys.md#app-cmd+shift+c) to copy the best text. The run folder also keeps a copy of the input and result.

## Run it on a file

```sh
deslop draft.md --app --copy
```

[`--app`](../reference/cli.md#--app) shows the run in the app. [`--copy`](../reference/cli.md#--copy) copies the result to the clipboard when the run ends.

## From any shell, without the app

[Quick start: the CLI](../quick-start/cli.md#pipe-text-through-it) shows how to pipe the clipboard through deslopify-me on macOS.
