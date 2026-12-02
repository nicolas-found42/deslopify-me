# Quick start: the CLI

The end result: one command reads a file, edits it, and writes the result to another file.

## Install

Install as in [Quick start: the app](app.md#install): clone the repository, run `uv sync --locked`, and export [`OPENROUTER_API_KEY`](../reference/environment.md#OPENROUTER_API_KEY) in `~/.zshenv`.

## Edit a file

```sh
uv run deslop.py draft.md -o edited.md --budget 0.10
```

The log goes to stderr. [`-o`](../reference/cli.md#--output) writes the result to `edited.md`; without it, the result goes to stdout. [`--budget`](../reference/cli.md#--budget) stops the run before the next round once it has spent ten cents.

## Read the outcome

The last lines of the log name the [outcome](../learn/acceptance.md) and the report:

```text
PASS: all 31 mandatory floors and preservation checks passed final document verification.
report: runs/20261202-141503/report.md  cost: $0.0412
```

The exit status is 0 only for [`PASS`](../reference/outcomes.md#PASS). Any other outcome exits 1 and still writes a result: see [what a run returns](../learn/acceptance.md#what-a-run-returns). The [run folder](../reference/run-folder.md) keeps the report, the scores and every try.

## Pipe text through it

```sh
pbpaste | uv run deslop.py - | pbcopy
```

`-` reads the text from stdin.

Next: [why deslopify-me works this way](../learn/why.md), or [every option](../reference/cli.md).
