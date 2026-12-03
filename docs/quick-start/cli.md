# Quick start: the CLI

Run one command to edit a text file. The command saves the result to a new file.

## Install

Follow the [install and key setup steps](app.md#install). Run the next command from the `deslopify-me` folder in the same terminal.

## Edit a file

```sh
uv run deslop.py draft.md -o edited.md --budget 0.10
```

Use the name of your input file in place of `draft.md`. Start with a short text that you can share with the judge and writer providers. The run folder also stores the input and the result on your computer.

The [`-o` option](../reference/cli.md#--output) writes the result to `edited.md`. Leave it out to print the result in the terminal. The log goes to the standard error stream.

The [`--budget` option](../reference/cli.md#--budget) sets a spending target of ten cents for this command. The run checks the target between rounds. A round in progress or the final checks can take the cost above the target.

## Read the outcome

The final lines of the log show the outcome, the report path, and the cost.

```text
PASS: all 31 mandatory floors and preservation checks passed final document verification.
report: runs/20261202-141503/report.md  cost: $0.0412
```

[`PASS`](../reference/outcomes.md#PASS) means the result passed the final checks. It exits with status 0. A finished or stopped run can write a result with a different outcome and exit with status 1. If an error ends the run, read the reason in the terminal and check the [run folder](../reference/run-folder.md) for its records. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

## Pipe text through it

```sh
pbpaste | uv run deslop.py - | pbcopy
```

On macOS, use this command to edit the text on your clipboard. The `-` option reads the text from the pipe.

Next: [why deslopify-me works this way](../learn/why.md), or [every option](../reference/cli.md).
