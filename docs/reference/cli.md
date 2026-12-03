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

## The app

When you open Setup without an input file, explicit command-line options override saved settings, even when you pass a built-in default such as `--profile general`. Settings you omit keep their saved values.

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

## What is measured

### `--profile`

```sh
deslop paper.md --profile academic
```

`general` (default) or `academic`. The profile gives the judge and writers the text's context. Both profiles require every parameter. See [profiles](../learn/profiles.md#profiles).

### `--audience`

```sh
deslop notes.md --audience "statistics researchers"
```

The intended reader. Default: `source`, which keeps the audience the text implies. See [audience](../learn/profiles.md#audience).

### `--allow`

```sh
deslop draft.md --allow robust,landscape
```

Comma-separated terms that may stay although a pattern flags them. See [allowed terms](../learn/profiles.md#allowed-terms).

### `--battery`

```sh
deslop draft.md --battery battery_deslop.json
```

The battery file. Default: `battery_deslop.json`. A battery that lacks a parameter or a floor is refused. See [the battery](../learn/parameters.md#the-battery).

### `--jev-model`

```sh
deslop draft.md --jev-model typesafe/jev-1.14-20261014
```

The judge model on OpenRouter. Default: `typesafe/jev-1.14-20261014`. A different judge does not inherit the floors' calibration. See [the judge](../learn/writers-and-judge.md#the-judge).

## Writers

### `--writers`

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,deepseek/deepseek-v4-flash
```

Comma-separated writers, each `provider:model`. Repeat a writer to give it more of the tries. Default: `deepseek/deepseek-v4-flash,mistralai/mistral-nemo`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `--price`

```sh
deslop draft.md --writers groq:some-model --price groq:some-model=0.10,0.50
```

Sets the dollars per million input and output tokens for a matching writer or fallback writer. A price override keeps the selected team unless you also pass `--writers`. `SPEC=free` counts the writer as free, and `SPEC=skip` leaves its spend out of the budget. Repeatable. See [prices](../learn/writer-team.md#prices).

### `--escalate`

```sh
deslop draft.md --escalate openrouter:deepseek/deepseek-v4-pro
```

Sets an optional fallback writer using `provider:model`. Pass `--escalate ''` to clear a saved fallback when opening Setup. The fallback can make a one-sentence edit after a unit goes two rounds without a better text. The same price rules apply as for [`--writers`](#--writers). In the app, open **Writer team** and use **Choose writer** under **Fallback writer**. See [how the app uses a fallback writer](../learn/search.md#escalation).

### `--temp`

```sh
deslop draft.md --temp 0.2,0.5
```

The writer temperature range, `low,high`. Each try draws its temperature from it. Default: `0.2,0.5`. See [a try](../learn/tries.md#a-try).

### `--system-file`

```sh
deslop draft.md --system-file prompts/plain.txt
```

A writer system prompt to use instead of the built-in one. The preservation instructions are still added. See [writers](../learn/writers-and-judge.md#writers).

## The search

### `--k`

```sh
deslop draft.md --k 12
```

Tries per round for each unit still searching, spread over the writers. Default: 12. See [rounds](../learn/search.md#rounds).

### `--patience`

```sh
deslop draft.md --patience 6
```

A unit stops after this many rounds without a new best text. Default: 6. See [patience](../learn/search.md#patience).

### `--polish`

```sh
deslop draft.md --polish 2
```

Rounds a passing unit keeps searching without a new best. Default: 0. See [polish](../learn/search.md#polish).

### `--unit-words`

```sh
deslop draft.md --unit-words 220
```

The size of a unit, in words. Default: 220. See [units](../learn/units.md#units).

### `--target-grade`

```sh
deslop draft.md --polish 2 --target-grade 0.9
```

A mean score that polishing aims for, after every floor passes. Default: none. See [acceptance](../learn/acceptance.md#outcomes).

## Limits

### `--budget`

```sh
deslop draft.md --budget 0.50
```

Stops before the next round once judge and writer spend reaches this many dollars. 0 means no budget. Default: 1.00. See [budget](../learn/limits.md#budget).

### `--max-rounds`

```sh
deslop draft.md --max-rounds 5
```

Stops after this many rounds. 0 means no limit, the default. Alias: `--max-iters`. See [limits](../learn/limits.md#the-limits).

### `--time-limit`

```sh
deslop draft.md --time-limit 5m
```

Stops after this long, cutting the round in progress. Takes `90s`, `5m` or `1h`. Default: none. See [time limit](../learn/limits.md#time-limit).

## Removed overrides

### `--tolerance`

```sh
deslop draft.md --tolerance 0
```

Accepted for compatibility. Only 0 is valid, because every parameter is mandatory. See [floors](../learn/parameters.md#floors).

### `--threshold`

Removed. Supplying it is an error: each parameter's floor lives in the battery. See [the battery](../learn/parameters.md#the-battery).
