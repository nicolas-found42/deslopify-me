# Keys

The keys of the app and of the run watcher. The footer of each screen shows the keys that work at that moment.

## Setup screen

The first screen of the app: the writer team on the left, the text and options on the right. See [Quick start: the app](../quick-start/app.md).

### `ctrl+r` {#setup-ctrl+r}

Starts the run. The run does not start while a writer has no known price, the text is empty or a field is invalid; the screen lists what to fix. See [prices](../learn/writer-team.md#prices).

### `ctrl+n` {#setup-ctrl+n}

Opens the model picker to add writers, from anywhere on the screen. See [the writer team](../learn/writer-team.md).

### `ctrl+t` {#setup-ctrl+t}

Tests the team: each writer gets one tiny request, and the table shows which work and why the others do not. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

### `ctrl+o` {#setup-ctrl+o}

Loads a text file into the text pane. See [units](../learn/units.md).

## Writer team table

These keys work while the team table has focus.

### `a` {#team-add}

Opens the model picker. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `p` {#team-price}

Sets the selected writer's price, in dollars per million input and output tokens, or `free`, or `skip`. See [prices](../learn/writer-team.md#prices).

### `delete`, `backspace`, `d` {#team-remove}

Removes the selected row. A model on the team twice keeps its other row. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `t` {#team-test}

Tests the team, like [`ctrl+t`](#setup-ctrl+t). See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

## Model picker

Lists each provider's live models, with context size and price. Typing filters the list; clicking a column title sorts by it. A ● marks a model already on the team, which you can add again.

### `space` {#picker-space}

Marks or unmarks the highlighted model. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `ctrl+s` {#picker-ctrl+s}

Adds the marked models, or the highlighted one when none is marked. `enter` on a row does the same. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `escape` {#picker-escape}

Closes the picker without adding. The same key cancels the price and save dialogs. See [the writer team](../learn/writer-team.md).

## Run screen

The dashboard of a run in progress. See [tries](../learn/tries.md) for what it shows.

### `s`, `q`, `escape` {#run-stop}

Stops after the round in progress: its tries finish and count. A second press stops now. After the run ends, goes back to the setup screen. See [stopping by hand](../learn/limits.md#stopping-by-hand).

### `x` {#run-stop-now}

Stops now: the tries in flight are dropped, and the report is written. See [stopping by hand](../learn/limits.md#stopping-by-hand).

### `v` {#run-view}

Cycles the text panel: the changes since the input, the latest winning edit alone, or the clean text. Struck-through words were cut, green words are new. See [the best text](../learn/search.md#the-best-text-and-the-archive).

### `right` {#run-right}

Shown as `→`. Spotlights the next try of the round in the text panel: live while it writes, then as a diff against its parent. Past the last try, it returns to the best text. See [a try](../learn/tries.md#a-try).

### `left` {#run-left}

Shown as `←`. Spotlights the previous try. See [a try](../learn/tries.md#a-try).

### `0–9` {#run-digits}

A digit shows that unit in detail. `0` follows the leading unit again and leaves any spotlighted try. See [units](../learn/units.md#units).

### `c` {#run-copy}

After the run: copies the result to the clipboard. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `w` {#run-save}

After the run: saves the result to a file you name. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `u` {#run-reuse}

After the run: goes back to the setup screen with the result as the new text, ready for another run. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `b` {#run-back}

After the run: goes back to the setup screen. See [run records](../learn/run-records.md).

`TEXTUAL_ANIMATIONS=none` turns off the fading and blinking. See [`TEXTUAL_ANIMATIONS`](environment.md#TEXTUAL_ANIMATIONS).

## Run watcher

[`observe.py watch`](tools.md#observe.py-watch) lists every text of a run or benchmark, with bars for parameters passing and writer calls that succeeded.

### `q` {#watch-q}

Quits the watcher. See [run records](../learn/run-records.md#verdicts).

### `f` {#watch-f}

Follows the running text. See [run records](../learn/run-records.md#verdicts).

### `j` {#watch-j}

Scrolls the detail pane down. See [run records](../learn/run-records.md#events).

### `k` {#watch-k}

Scrolls the detail pane up. See [run records](../learn/run-records.md#events).
