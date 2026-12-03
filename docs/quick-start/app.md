# Quick start: the app

The end result: the app edits a pasted text, and you copy the result to the clipboard.

## Install

You need Python 3.11 or later, [uv](https://docs.astral.sh/uv/), and an OpenRouter API key for [the judge](../learn/writers-and-judge.md#the-judge).

```sh
git clone https://github.com/nicolas-found42/deslopify-me
cd deslopify-me
uv sync --locked
```

Export the key in `~/.zshenv`, so every zsh session has it. Never paste a key into a command line or a document.

```sh
export OPENROUTER_API_KEY=...
```

## Open the app

```sh
uv run deslop.py
```

With no input, the command opens the app. It opens in a new Ghostty window when [Ghostty](https://ghostty.org) is installed. [`--here`](../reference/cli.md#--here) keeps it in the current terminal.

![The setup screen: the writer team on the left, the text and options on the right](../assets/tui-setup.svg)

## Build the writer team

The left pane lists the [writer team](../learn/writer-team.md). The default team has two OpenRouter models. Press [`a`](../reference/keys.md#team-add) to add a model from any [provider](../reference/providers.md) whose key is set. A model without a known [price](../learn/writer-team.md#prices) shows a red `?`. Select it and press [`p`](../reference/keys.md#team-price) to give it one.

## Paste the text and start

Paste the text into the right pane. Press [`ctrl+r`](../reference/keys.md#setup-ctrl+r) to start.

The run screen shows the best text so far as a word diff, the [parameters](../learn/parameters.md) it must pass, and each [try](../learn/tries.md) the writers are making.

![The run screen during round 4](../assets/tui-run.svg)

## Take the result

The run searches until its result passes or you stop it: an app run has [no limits](../learn/limits.md#app-runs-have-no-limits). See [what a run returns](../learn/acceptance.md#what-a-run-returns). Press [`c`](../reference/keys.md#run-copy) to copy the result, or [`w`](../reference/keys.md#run-save) to save it. The run folder also holds it as [`best.txt`](../reference/run-folder.md#best.txt).

Next: [what the run screen shows](../learn/tries.md), or [why deslopify-me works this way](../learn/why.md).
