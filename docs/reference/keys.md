# Keys

The keys of the app and run watcher. Look at the bottom of the screen for the available actions.

## Setup screen

Use Setup to enter your text and review the writer team before you start. Read the [app quick start](../quick-start/app.md) for the first run.

### `f1` {#app-help}

Opens **How to use the app** in Setup or during a run. In a help topic, press Escape to return to the topic list. Press Escape again to close help, or press F1 to close it directly. See [writers and the judge](../learn/writers-and-judge.md).

### `f2` {#app-actions}

Opens **Actions** from setup, the writing desk, or the run screen. Type words from a command name or shortcut to narrow the list. Use the arrow keys to choose a match, Enter to run it, and Esc to return. The list follows the current screen. The model picker has its own F2 shortcut for choosing a [writer provider](../learn/writer-team.md#writers-and-providers).

### `f8` {#setup-writing-desk}

Opens the **Writing desk**. The draft fills a centered page. The status line shows the word count and your logical line and column. Press F8 or Esc to return to setup. Tab returns to the setup controls. F6 selects the current line and F7 selects the entire [input text](../learn/units.md).

### `ctrl+r` {#setup-ctrl+r}

Starts the run. If you must make a change before you can start, Setup lists what to fix. Common problems are missing keys, missing writer prices, and an empty text box. See [prices](../learn/writer-team.md#prices).

### `ctrl+n` {#setup-ctrl+n}

Opens the model picker to add writers, from anywhere on the screen. See [the writer team](../learn/writer-team.md).

### `ctrl+t` {#setup-ctrl+t}

Sends one short request per distinct eligible model, including the fallback writer. The team table shows which writers answered. It gives the reason for each error. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

### `ctrl+o` {#setup-ctrl+o}

Loads a text file into the text pane. See [units](../learn/units.md).

## Writer team table

These keys work while the team table has focus.

### `a` {#team-add}

Opens the model picker. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `e` {#team-effort}

Opens the selected writer’s reasoning choices. Use the arrow keys to highlight a choice, Enter to save, or Escape to cancel. Copies of the same provider and model share the setting. See [reasoning effort](../learn/writer-team.md#reasoning-effort).

### `p` {#team-price}

Sets the selected writer's price. Enter the price of one million input tokens and one million output tokens in dollars. You can also enter `free` for a free model or `skip` to omit writer cost from the app's total. See [prices](../learn/writer-team.md#prices).

### `delete`, `backspace`, `d` {#team-remove}

Removes the selected row. A model on the team twice keeps its other row. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `t` {#team-test}

Tests the team, like [`ctrl+t`](#setup-ctrl+t). See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

## Model picker

Lists each provider's models. Context size shows how much text a model can use at once. Type part of a model name to find it. Press F2 to choose a provider, F3 to inspect the selected model, and F4 to choose a sort order. Enter in the filter focuses the results. Clicking a column title also changes the sort order. A dot (●) marks a model already on the team. You can add it again.

### `space` {#picker-space}

Marks or unmarks the highlighted model. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `ctrl+s` {#picker-ctrl+s}

Adds the marked models. If you have no marked models, it adds the highlighted one. Enter on a model row does the same. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `escape` {#picker-escape}

Closes the picker without adding. The same key cancels the price and save dialogs. See [the writer team](../learn/writer-team.md).

## Run screen

Use ↑ and ↓ to scroll one row. Use Page Up and Page Down to scroll a screen. Home and End move to the first and last rows. You can also use the mouse wheel.

On a small screen the overview shows the start and end of the selected text, its scores, and recent problems. An ellipsis (…) marks text that continues in a detail view. Click a linked heading or press **g** to open a section. **Writers at work** lists every [try](../learn/tries.md). **Log** shows each event with its time since the run began. When you scroll down in Log, the list holds your place. Press Home to see new events.

### `g` {#run-sections}

Opens **Sections and keys**. Use ↑ and ↓ to choose a section or an action. Press Enter to open it, or click its name. Escape closes the menu. See [the stages of a try](../learn/tries.md#the-stages-of-a-try).

### `tab`, `shift+tab`, `enter` {#run-pane-focus}

In the overview, press Tab to focus a pane or Shift+Tab to focus the previous one. The highlighted pane scrolls into view. Press Enter to open it and inspect the [current edit or its checks](../learn/search.md).

### `escape` {#run-overview}

Closes the menu or returns from a section to the overview. You can keep reading while the run continues. See [stopping by hand](../learn/limits.md#stopping-by-hand).

### `left_square_bracket`, `right_square_bracket` {#run-parts}

Use **[** and **]** to move to the previous or next [unit](../learn/units.md#units), including units beyond nine. A unit is a part of the text that the app edits on its own. The text view follows the unit you choose.

### `s`, `q` {#run-stop}

Asks the run to stop after this round. Its tries can finish. Press **x** to stop immediately. After the run ends, either key returns to setup. See [stopping by hand](../learn/limits.md#stopping-by-hand).

### `x` {#run-stop-now}

Stops the run now and writes the report. Work on unfinished tries stops. See [stopping by hand](../learn/limits.md#stopping-by-hand).

### `t` {#run-read}

Shows the [best text](../learn/search.md#the-best-text-and-the-archive) for the selected unit while the run is in progress. Use this key to read the wording without edit marks or return from a try. After the run ends, it opens **Run result**.

### `v` {#run-view}

Changes the text view. During a run, the views show changes from your input, changes from the last edit, and the best text without marks. In **Run result**, press **v** to compare the entire delivered document with its input. Press **v** again to read the delivered wording without edit marks. In a comparison, underlines mark added words and a line through a word marks a cut. The writer's explanation appears above the comparison when it is available. See [the best text](../learn/search.md#the-best-text-and-the-archive).

### `right` {#run-right}

Shows the next try in the text panel. The panel can show the new words as they arrive. After the writer finishes, it compares the try with the text that the writer started from. After the last try, it returns to the best text. See [a try](../learn/tries.md#a-try).

### `left` {#run-left}

Shows the previous try. See [a try](../learn/tries.md#a-try).

### `0–9` {#run-digits}

Press a number from 1 to 9 to view that unit. Press `0` to leave the try view and let the app choose the unit again. See [units](../learn/units.md#units).

### `c` {#run-copy}

Copies the result to the clipboard after the run. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `w` {#run-save}

Saves the result to a file you name after the run. The default is `deslopified.txt` in the app's current directory. Enter a full path to save somewhere else. If the file exists, choose a new name or confirm that you want to replace it. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `u` {#run-reuse}

Returns to Setup with the result in the text box. You can start another run from that text. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `b` {#run-back}

Returns to Setup after the run. See [run records](../learn/run-records.md).

`TEXTUAL_ANIMATIONS=none` turns off the fading and blinking. See [`TEXTUAL_ANIMATIONS`](environment.md#TEXTUAL_ANIMATIONS).

## Run watcher

[`deslop-observe watch`](tools.md#deslop-observe-watch) lists the texts in a run or benchmark. Press **Up** or **Down** to choose one. The watcher keeps your selection while it updates the list.

### `q` {#watch-q}

Closes the watcher. The run continues. See [run records](../learn/run-records.md#verdicts).

### `f` {#watch-f}

Follows the active text again after you chose one with the arrow keys. See [run records](../learn/run-records.md#verdicts).

### `j` {#watch-j}

Scrolls the detail pane down. See [run records](../learn/run-records.md#events).

### `k` {#watch-k}

Scrolls the detail pane up. See [run records](../learn/run-records.md#events).
