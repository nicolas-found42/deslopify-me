# Watch runs live

The end result: a live terminal view of a run or a benchmark, with progress bars for each text.

This guide assumes [run records](../learn/run-records.md).

## Open the watcher

```sh
uv run python observe.py watch bench/20261202-140000-oc
```

[`observe.py watch`](../reference/tools.md#observe.py-watch) takes a run folder or a benchmark folder. It lists every text with its phase, a bar for parameters passing and a bar for writer calls that succeeded.

## Read the selected text

The detail pane shows what the selected text is doing now; [`observe.py watch`](../reference/tools.md#observe.py-watch) lists what it holds.

## Move around

Arrow keys select a text. [`f`](../reference/keys.md#watch-f) follows the running one. [`j`](../reference/keys.md#watch-j) and [`k`](../reference/keys.md#watch-k) scroll the detail pane. [`q`](../reference/keys.md#watch-q) quits.

## Watch a single run in the app instead

A run started from the app already has its own dashboard. The watcher is for runs started from the command line or by the benchmark.
