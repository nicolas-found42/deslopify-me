# The run folder

Every run writes its files to a new folder under `runs/`, or to the folder you choose with [`--out-dir`](cli.md#--out-dir). If the folder already contains run files, choose a different one. [Run records](../learn/run-records.md#the-run-folder) explains what the files are for.

The files contain the submitted text. They never contain a key.

## Files

### `input.txt`

The input, exactly as read. See [run records](../learn/run-records.md#the-run-folder).

### `best.txt`

The text the run returns: the validated document after a `PASS`, otherwise the text [what a run returns](../learn/acceptance.md#what-a-run-returns) describes. See [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `report.md`

The run's report: the outcome, the scores before and after for each parameter, where the tries ended, each writer's tries, wins, errors, latency and cost, and the certification. See [outcomes](../learn/acceptance.md#outcomes).

### `evaluation.json`

The evaluation of the returned text: every parameter's record with its raw answer, the floors, the final validation, and the scoring policy's metadata: rubric and schema versions, policy hash, requested and served judge, and text hashes. See [final validation](../learn/acceptance.md#final-validation).

The Rust editor also records its client identity, version and evaluator endpoint. After a complete final evaluation, its native score receipt links the returned text to the local and final scores used to calculate the result. The calibration command checks these values against the recorded requests and responses. [Calibration evidence](../notes/calibration.md)

### `history.json`

The scores of every round, the final and baseline scores, the archive of best texts and each unit's state. See [the search](../learn/search.md).

### `events.jsonl`

One [event](events.md) per line, for every step of the run. [`deslop-observe report`](tools.md#deslop-observe-report) reads it. See [events](../learn/run-records.md#events).

### `requests`

A folder of the judge requests and responses, without credentials. Each holds the text it judged. See [the judge](../learn/writers-and-judge.md#the-judge).

## Outside the run folder

### `settings.json`

`~/.config/deslopify-me/settings.json`, or under [`XDG_CONFIG_HOME`](environment.md#XDG_CONFIG_HOME). The app remembers the writer team, prices, reasoning choices and optional fallback writer here. It never holds a key or an input text. See [the writer team](../learn/writer-team.md).
