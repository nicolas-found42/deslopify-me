# Keys

The shortcuts of the desktop app and the run watcher. In the app, ⌘ is the Command key on macOS and Ctrl on Windows and Linux. Press ⌘K to find any action by name.

## The app

Shortcuts are listed in the Explain panel or under **Glossary and keyboard shortcuts** in a narrow window. Use Tab and Shift+Tab to move among controls. Press Enter or Space to activate the focused control. Page Up and Page Down scroll the pane that contains keyboard focus. Use ⌘+ and ⌘− to zoom, or ⌘0 to reset. Read the [app quick start](../quick-start/app.md) for the first run.

### `f1` {#app-tour}

Starts a five-step tour of the workspace. Use **Next** and **Back** to move through it. Escape or **Skip the tour** closes it. See [writers and the judge](../learn/writers-and-judge.md).

### `cmd+k` {#app-cmd+k}

Opens **Find an action**. Type words from an action's name to narrow the list. Press Tab to reach the matches, then Enter to run the focused match. Escape closes the list. See [the stages of a try](../learn/tries.md#the-stages-of-a-try) for what each step shows.

### `cmd+1`, `cmd+2`, `cmd+3`, `cmd+4`, `cmd+5` {#app-steps}

Goes to step 1 **Your text**, 2 **Your helpers**, 3 **Watch it work**, 4 **Final check** or 5 **Your result**. Steps 3 to 5 open once a run has reached them, and steps 1 and 2 reopen when it ends. During a run the app follows the active step until you choose one yourself. See [the stages of a try](../learn/tries.md#the-stages-of-a-try).

### `cmd+o` {#app-cmd+o}

Opens a text file into **Your text**. You can also drop a file on the window. The app reads UTF-8 text only. See [units](../learn/units.md).

### `cmd+n` {#app-cmd+n}

Opens the model picker to add helpers. The app calls [writers](../learn/writer-team.md) helpers. Choose a provider, select one or more models, then confirm with the **Add** button. Use **Next models** to browse, or type an unlisted model ID and select the matching **Use model ID** entry. See [writers and providers](../learn/writer-team.md#writers-and-providers).

### `cmd+t` {#app-cmd+t}

Sends one short request to each distinct helper, including the backup helper. Providers may charge for these requests. Each helper card shows whether it answered and why a test failed when that information is available. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

### `cmd+enter` {#app-cmd+enter}

Starts the run. If something must change first, **Ready to start?** lists it. Common problems are a missing key, a missing price, and an empty text box. See [prices](../learn/writer-team.md#prices).

### `cmd+period` {#app-cmd+period}

Asks the run to stop after this round. The attempts in flight finish and count. **Stop now and keep the best version** in step 3 stops at once. See [stopping by hand](../learn/limits.md#stopping-by-hand).

### `cmd+shift+c` {#app-cmd+shift+c}

Copies the result after the run. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `cmd+s` {#app-cmd+s}

Saves the result as a file you choose. The app will not write over a file in a run folder. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

## Run watcher

[`deslop-observe watch`](tools.md#deslop-observe-watch) lists the texts in a run or benchmark. Press **Up** or **Down** to choose one. The watcher keeps your selection while it updates the list.

### `q` {#watch-q}

Closes the watcher. The run continues. See [run records](../learn/run-records.md#verdicts).

### `f` {#watch-f}

Follows the active text again after you chose one with the arrow keys. See [run records](../learn/run-records.md#verdicts).

### `r` {#watch-r}

Refreshes the run list and details immediately. Use it with [`--every 0`](tools.md#deslop-observe-watch---every) to refresh only when you choose. See [run records](../learn/run-records.md#events).

### `j` {#watch-j}

Scrolls the detail pane down. See [run records](../learn/run-records.md#events).

### `k` {#watch-k}

Scrolls the detail pane up. See [run records](../learn/run-records.md#events).
