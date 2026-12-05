# Watch runs live

Use the watcher to see which texts are waiting, which are in progress, and how a run ended.

## Open the watcher

Open a terminal in the deslopify-me folder. Use the path to the [run folder](../learn/run-records.md#the-run-folder) that you want to watch.

```sh
deslop-observe watch runs/20261202-141503
```

For a benchmark, give the benchmark folder instead. The watcher lists its texts by name and shows the state of each one. If there are no texts, check that you selected the correct folder and that the run has started.

## Read the selected text

A **try** is a proposed edit. The watcher shows how many tries finished in the current **round**, or batch of tries. After scoring, the watcher lists the parameters that are below their **floors**. A floor is the lowest score a parameter accepts. [Tries](../learn/tries.md) and [Parameters](../learn/parameters.md#floors) explain the checks.

After a run ends, read its **outcome** to see whether the result passed final validation. Read the **run verdict** to see whether writer problems limited the run. The log at the end of the details shows recent messages. Use [`deslop-observe report`](../reference/tools.md#deslop-observe-report) to read the full report.

## Move around

- Press **Up** or **Down** to select a text. The watcher keeps your selection when the list updates.
- Press **f** to follow the active text again.
- Press **r** to refresh the run list and details immediately.
- Press **j** to scroll down through the selected text's details. Press **k** to scroll up.
- Press **q** to close the watcher. The run continues.

## Watch a single run in the app instead

A run you start in the app displays its own [run dashboard](../quick-start/app.md#paste-the-text-and-start).
