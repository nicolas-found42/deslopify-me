# Command line

`deslop.py` edits a text from the command line, or opens the app. Every option below is checked against its parser.

```sh
uv run deslop.py draft.md -o edited.md
```

## Input and output

### `input`

```sh
uv run deslop.py draft.md
```

The text file to edit, or `-` to read stdin. With no input on a terminal, the app opens. The result goes to stdout and the log to stderr. See [Quick start: the CLI](../quick-start/cli.md) and [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `--output`

```sh
uv run deslop.py draft.md -o edited.md
```

Writes the result to this file instead of stdout. Short form `-o`. A run that ends in an error writes nothing over the file. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `--out-dir`

```sh
uv run deslop.py draft.md --out-dir runs/my-draft
```

Where the run files go. Default: `runs/<timestamp>/`. In the app it applies to the first run only, so a second run cannot overwrite the first. See [run records](../learn/run-records.md#the-run-folder).

### `--copy`

```sh
uv run deslop.py draft.md --copy
```

Copies the result to the clipboard when the run ends, instead of writing it to stdout. See [Deslop the clipboard](../guides/deslop-the-clipboard.md) and [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `--check-against`

```sh
uv run deslop.py edited.md --check-against draft.md
```

Runs the [content gates](../learn/tries.md#the-content-gates) on the input against this original, offline, and prints JSON. Makes no API call and needs no key. Exits 0 when the checks pass, 1 when they fail and 2 when a file cannot be read. A pass does not prove the meaning is the same: the JSON says whether a meaning review is still required. See [Check an edit offline](../guides/check-an-edit-offline.md).

## The app

### `--tui`

```sh
uv run deslop.py draft.md --tui
```

Opens the app instead of printing a log. With a file, the run starts at once; with none, the setup screen opens. See [Quick start: the app](../quick-start/app.md) and [writers and the judge](../learn/writers-and-judge.md).

### `--here`

```sh
uv run deslop.py --here
```

Opens the app in this terminal instead of a new Ghostty window. [`DESLOP_NO_GHOSTTY`](environment.md#DESLOP_NO_GHOSTTY) does the same for every run. See [Quick start: the app](../quick-start/app.md#open-the-app) and [writers and the judge](../learn/writers-and-judge.md).

### `--no-hold`

```sh
uv run deslop.py draft.md --tui --no-hold
```

Closes the app when the run ends, instead of waiting for a key. See [limits](../learn/limits.md#stopping-by-hand).

## What is measured

### `--profile`

```sh
uv run deslop.py paper.md --profile academic
```

`general` (default) or `academic`. The profile gives the judge and writers the text's context. Both profiles require every parameter. See [profiles](../learn/profiles.md#profiles).

### `--audience`

```sh
uv run deslop.py notes.md --audience "statistics researchers"
```

The intended reader. Default: `source`, which keeps the audience the text implies. See [audience](../learn/profiles.md#audience).

### `--allow`

```sh
uv run deslop.py draft.md --allow robust,landscape
```

Comma-separated terms that may stay although a pattern flags them. See [allowed terms](../learn/profiles.md#allowed-terms).

### `--battery`

```sh
uv run deslop.py draft.md --battery battery_deslop.json
```

The battery file. Default: `battery_deslop.json`. A battery that lacks a parameter or a floor is refused. See [the battery](../learn/parameters.md#the-battery).

### `--jev-model`

```sh
uv run deslop.py draft.md --jev-model typesafe/jev-1.14-20261014
```

The judge model on OpenRouter. Default: `typesafe/jev-1.14-20261014`. A different judge does not inherit the floors' calibration. See [the judge](../learn/writers-and-judge.md#the-judge).

## Writers

### `--writers`

```sh
uv run deslop.py draft.md --writers groq:openai/gpt-oss-20b,deepseek/deepseek-v4-flash
```

Comma-separated writers, each `provider:model`. Repeat a writer to give it more of the tries. Default: `deepseek/deepseek-v4-flash,mistralai/mistral-nemo`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `--price`

```sh
uv run deslop.py draft.md --writers groq:some-model --price groq:some-model=0.10,0.50
```

The dollars per million input and output tokens for a writer with no known price. `SPEC=free` counts it as free; `SPEC=skip` leaves its spend out of the budget. Repeatable. See [prices](../learn/writer-team.md#prices).

### `--escalate`

```sh
uv run deslop.py draft.md --escalate openrouter:deepseek/deepseek-v4-pro
```

A stronger writer, `provider:model`, for the one-sentence edits of a unit that has gone two rounds without a new best. It is priced like [`--writers`](#--writers) and is not in the normal rotation. In the app, **Choose…** beside **escalate to** picks it. Default: none. See [escalation](../learn/search.md#escalation).

### `--temp`

```sh
uv run deslop.py draft.md --temp 0.2,0.5
```

The writer temperature range, `low,high`. Each try draws its temperature from it. Default: `0.2,0.5`. See [a try](../learn/tries.md#a-try).

### `--system-file`

```sh
uv run deslop.py draft.md --system-file prompts/plain.txt
```

A writer system prompt to use instead of the built-in one. The preservation instructions are still added. See [writers](../learn/writers-and-judge.md#writers).

## The search

### `--k`

```sh
uv run deslop.py draft.md --k 12
```

Tries per round for each unit still searching, spread over the writers. Default: 12. See [rounds](../learn/search.md#rounds).

### `--patience`

```sh
uv run deslop.py draft.md --patience 6
```

A unit stops after this many rounds without a new best text. Default: 6. See [patience](../learn/search.md#patience).

### `--polish`

```sh
uv run deslop.py draft.md --polish 2
```

Rounds a passing unit keeps searching without a new best. Default: 0. See [polish](../learn/search.md#polish).

### `--unit-words`

```sh
uv run deslop.py draft.md --unit-words 220
```

The size of a unit, in words. Default: 220. See [units](../learn/units.md#units).

### `--target-grade`

```sh
uv run deslop.py draft.md --polish 2 --target-grade 0.9
```

A mean score that polishing aims for, after every floor passes. Default: none. See [acceptance](../learn/acceptance.md#outcomes).

## Limits

### `--budget`

```sh
uv run deslop.py draft.md --budget 0.50
```

Stops before the next round once judge and writer spend reaches this many dollars. 0 means no budget. Default: 1.00. See [budget](../learn/limits.md#budget).

### `--max-rounds`

```sh
uv run deslop.py draft.md --max-rounds 5
```

Stops after this many rounds. 0 means no limit, the default. Alias: `--max-iters`. See [limits](../learn/limits.md#the-limits).

### `--time-limit`

```sh
uv run deslop.py draft.md --time-limit 5m
```

Stops after this long, cutting the round in progress. Takes `90s`, `5m` or `1h`. Default: none. See [time limit](../learn/limits.md#time-limit).

## Removed overrides

### `--tolerance`

```sh
uv run deslop.py draft.md --tolerance 0
```

Kept for old scripts. Only 0 is valid, because every parameter is mandatory. See [floors](../learn/parameters.md#floors).

### `--threshold`

Removed. Supplying it is an error: each parameter's floor lives in the battery. See [the battery](../learn/parameters.md#the-battery).
