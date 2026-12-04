# Command line

`deslop` edits text from the command line or opens the terminal app. Every option below is checked against its parser.

```sh
deslop draft.md -o edited.md
```

## Input and output

### `input`

```sh
deslop draft.md
```

The text file to edit, or `-` to read stdin. With no input on a terminal, the app opens. The result goes to stdout and the log to stderr. See [Quick start: the CLI](../quick-start/cli.md) and [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `--output`

```sh
deslop draft.md -o edited.md
```

Writes the result to this file instead of stdout. Short form `-o`. A run that ends in an error writes nothing over the file. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `--out-dir`

```sh
deslop draft.md --out-dir runs/my-draft
```

Choose a folder for the run files. If it already holds run files, choose a different folder. The app uses this path for its first run. Later runs use new folders under `runs/`. The default is `runs/<timestamp>/`, with a number added when two runs start in the same second. See [run records](../learn/run-records.md#the-run-folder).

### `--copy`

```sh
deslop draft.md --copy
```

Copies the result to the clipboard when the run ends, instead of writing it to stdout. See [Deslop the clipboard](../guides/deslop-the-clipboard.md) and [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `--check-against`

```sh
deslop edited.md --check-against draft.md
```

Runs the [content gates](../learn/tries.md#the-content-gates) on the input against this original, offline, and prints JSON. Makes no API call and needs no key. Exits 0 when the checks pass, 1 when they fail and 2 when a file cannot be read. A pass does not prove the meaning is the same: the JSON says whether a meaning review is still required. See [Check an edit offline](../guides/check-an-edit-offline.md).

### `--profile`

Select `general` (the default) or `academic` for the current invocation. Both profiles use the same [exact-preservation checks](../learn/units.md#protected-material). The academic profile asks the writer to retain scholarly qualifications, attribution and technical terms.

## The app

The app and command line use your saved team. Explicit writer choices apply to the current invocation.

### `--tui`

```sh
deslop draft.md --tui
```

Opens the app instead of printing a log. With a file, the run starts at once; with none, the setup screen opens. See [Quick start: the app](../quick-start/app.md) and [writers and the judge](../learn/writers-and-judge.md).

### `--here`

```sh
deslop --here
```

The editor uses the current terminal by default. Existing commands can still pass this flag. See [Quick start: the app](../quick-start/app.md#open-the-app) and [writers and the judge](../learn/writers-and-judge.md).

### `--no-hold`

```sh
deslop draft.md --tui --no-hold
```

Closes the app when the run ends, instead of waiting for a key. See [limits](../learn/limits.md#stopping-by-hand).

## Writers

### `--writers`

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,deepseek/deepseek-v4-flash
```

Comma-separated writers, each `provider:model`. Repeat a writer to give it more of the tries. On first use, create your team in the app or supply this option. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `--price`

```sh
deslop draft.md --writers groq:some-model --price groq:some-model=0.10,0.50
```

Sets the dollars per million input and output tokens for a matching writer or fallback writer. A price override keeps the selected team unless you also pass `--writers`. `SPEC=free` counts the writer as free, and `SPEC=skip` leaves its spend out of the cost estimate. Repeatable. See [prices](../learn/writer-team.md#prices).

### `--escalate`

```sh
deslop draft.md --escalate openrouter:deepseek/deepseek-v4-pro
```

Sets an optional fallback writer using `provider:model`. Pass `--escalate ''` to clear a saved fallback when opening Setup. The fallback can make a one-sentence edit after a unit goes two rounds without a better text. The same price rules apply as for [`--writers`](#--writers). In the app, open **Writer team** and use **Choose writer** under **Fallback writer**. See [how the app uses a fallback writer](../learn/search.md#escalation).

## Editing policy

A run uses the selected profile and the audience implied by the source. The judge and the 31 mandatory floors come from the bundled policy. Sections target 220 words. Each round schedules one try per writer slot per active section with temperatures from 0.2 to 0.5. The run finishes when the document passes final verification or you stop it. Press Ctrl+C once to finish the round or twice to stop immediately. See [the search](../learn/search.md) and [stopping a run](../learn/limits.md).
