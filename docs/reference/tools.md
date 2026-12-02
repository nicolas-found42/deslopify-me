# Tools

The scripts besides `deslop.py`: one explains runs, one benchmarks deslopify-me, and three build and calibrate the battery. Every option below is checked against its parser.

## observe.py

Explains a run, or every text of a benchmark, from its events. [Run records](../learn/run-records.md#verdicts) explains the verdicts it gives.

### `observe.py report`

```sh
uv run python observe.py report runs/20261202-141503
```

Prints the explanation: the verdict, where every try ended, where the time went, which parameters moved, why the meaning audit rejected tries, and how each writer behaved. On a benchmark folder it summarizes every text, then each one. See [Find out why a run did not pass](../guides/why-a-run-did-not-pass.md) and [verdicts](../learn/run-records.md#verdicts).

### `observe.py report PATH`

A run folder, a benchmark folder, or an `events.jsonl` file. See [run records](../learn/run-records.md#the-run-folder).

### `observe.py report --json`

```sh
uv run python observe.py report runs/20261202-141503 --json
```

Prints the same explanation as JSON. See [run records](../learn/run-records.md#events).

### `observe.py watch`

```sh
uv run python observe.py watch bench/20261202-140000-oc
```

Opens the live watcher: every text with bars for parameters passing and writer calls that succeeded, and for the selected text the current round's tries, any rate-limit countdown, patience left per unit and the latest log. Its [keys](keys.md#run-watcher) select, follow and scroll. See [Watch runs live](../guides/watch-runs-live.md) and [run records](../learn/run-records.md#verdicts).

### `observe.py watch PATH`

A run folder or a benchmark folder. See [run records](../learn/run-records.md#the-run-folder).

### `observe.py watch --every`

```sh
uv run python observe.py watch bench/20261202-140000-oc --every 2
```

Seconds between refreshes. Default: 1. See [run records](../learn/run-records.md#events).

## bench.py

Runs deslopify-me in full, live, on a set of texts and reports what it did, including checks the run itself never saw. Results go to `bench/<timestamp>-<tag>/`. See [Run the benchmark](../guides/run-the-benchmark.md).

### `bench.py --set`

```sh
uv run python bench.py --set heldout
```

`pairs` (the sloppy side of the corpus pairs), `heldout` (the held-out texts), or `all`, the default. See [Run the benchmark](../guides/run-the-benchmark.md) and [run records](../learn/run-records.md).

### `bench.py --ids`

```sh
uv run python bench.py --set heldout --ids h-bullets,h-long-memo
```

Comma-separated text ids to run, from the chosen set. See [run records](../learn/run-records.md).

### `bench.py --writers`

```sh
uv run python bench.py --writers opencode-go:deepseek-v4.1-flash,opencode-go:deepseek-v4.1-flash
```

The writer team, as for [`--writers`](cli.md#--writers). See [the writer team](../learn/writer-team.md).

### `bench.py --budget`

Dollars per text. Default: 0.25. See [budget](../learn/limits.md#budget).

### `bench.py --k`

Tries per round for each unit. Default: 12. See [rounds](../learn/search.md#rounds).

### `bench.py --patience`

Rounds without a new best before a unit stops. Default: 6. See [patience](../learn/search.md#patience).

### `bench.py --polish`

Rounds a passing unit keeps searching. Default: 0. See [polish](../learn/search.md#polish).

### `bench.py --temp`

The writer temperature range, `low,high`. Default: `0.2,0.5`. See [a try](../learn/tries.md#a-try).

### `bench.py --parallel`

Texts processed at the same time. Default: 4. See [the writer team](../learn/writer-team.md#when-a-writer-fails).

### `bench.py --system-file`

```sh
uv run python bench.py --set heldout --system-file prompts/plain.txt --tag plain
```

A writer system prompt to test instead of the built-in one. See [writers](../learn/writers-and-judge.md#writers).

### `bench.py --tag`

A label added to the results folder's name. See [run records](../learn/run-records.md#the-run-folder).

### `bench.py --tolerance`

Kept for old scripts; only 0 is valid. See [floors](../learn/parameters.md#floors).

### `bench.py --threshold`

Removed; supplying it is an error. See [the battery](../learn/parameters.md#the-battery).

## calibration.py

Prepares runs for human labels, freezes the labels, and measures floors against them. It makes no API call except `compare-framing`. See [Calibrate the floors](../guides/calibrate-the-floors.md).

### `calibration.py DATASET`

```sh
uv run python calibration.py dataset.jsonl --out calibration-report.json --max-false-accept 0.05 --max-false-reject 0.10
```

Measures every parameter's floor on a frozen, human-labeled dataset and writes a report: each parameter's false-acceptance and false-rejection rates with intervals, reliability diagnostics, and the rate at which whole documents pass every parameter. Floors are chosen on the calibration split only. See [calibration](../learn/calibration.md#calibration).

### `calibration.py --out`

Where the report goes. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py --max-false-accept`

The highest acceptable share of defective texts that pass, chosen before looking at results. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py --max-false-reject`

The highest acceptable share of acceptable texts that fail. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py --confidence`

The confidence level of the intervals. Default: 0.95. See [calibration](../learn/calibration.md#calibration).

### `calibration.py --diagnostic`

```sh
uv run python calibration.py tests/fixtures/calibration-diagnostic.jsonl --out calibration-diagnostic.json --max-false-accept 0.05 --max-false-reject 0.10 --diagnostic
```

Accepts an explicitly synthetic fixture. Its report exercises the code and never validates a floor. See [calibration](../learn/calibration.md#calibration).

### `calibration.py prepare`

```sh
uv run python calibration.py prepare cases.jsonl --name editorial-calibration-v1 --out annotations.jsonl
```

Reads each listed run's input, result, evaluation and saved judge requests, checks their hashes and the served judge, and writes annotation records with every human label empty. See [calibration](../learn/calibration.md#calibration).

### `calibration.py prepare CASES`

A JSONL case manifest: one row per case with its id, document family, split, genre and run folder. See [calibration](../learn/calibration.md#calibration).

### `calibration.py prepare --name`

The dataset's name. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py prepare --out`

Where the annotation records go. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py freeze`

```sh
uv run python calibration.py freeze annotations.jsonl --out dataset.jsonl
```

Validates the completed labels and freezes the dataset with a timestamp and a digest over the test cases. It refuses to refreeze changed test labels. See [calibration](../learn/calibration.md#calibration).

### `calibration.py freeze ANNOTATIONS`

The labeled annotation records. See [calibration](../learn/calibration.md#calibration).

### `calibration.py freeze --out`

Where the frozen dataset goes. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py plan`

```sh
uv run python calibration.py plan
```

Prints the false-positive budget each parameter has, and the number of clean passages needed to show it. With 31 mandatory parameters, letting 90% of clean passages through needs each parameter's false-positive rate under 0.34%. See [calibration](../learn/calibration.md#calibration).

### `calibration.py plan --parameters`

The number of parameters. Default: the installed battery's. See [calibration](../learn/calibration.md#calibration).

### `calibration.py plan --target-pass`

The share of clean passages that should pass every parameter. Default: 0.90. See [calibration](../learn/calibration.md#calibration).

### `calibration.py plan --confidence`

The confidence level. Default: 0.95. See [calibration](../learn/calibration.md#calibration).

### `calibration.py plan --json`

Prints the plan as JSON. See [calibration](../learn/calibration.md#calibration).

### `calibration.py template`

```sh
uv run python calibration.py template --out cases.jsonl --per-genre 40
```

Writes an empty case manifest across 12 genres, families split 60/20/20 into development, calibration and frozen test. See [calibration](../learn/calibration.md#calibration).

### `calibration.py template --out`

Where the manifest goes. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py template --per-genre`

Cases per genre. Default: 40. See [calibration](../learn/calibration.md#calibration).

### `calibration.py compare-framing`

```sh
uv run python calibration.py compare-framing labeled.jsonl --out framing.json
```

Live: scores labeled records with "is this defect present?" questions and with "is the text free of it?" questions, and counts false acceptance and false rejection for each. It needs [`OPENROUTER_API_KEY`](environment.md#OPENROUTER_API_KEY) and never changes a floor. See [parameters](../learn/parameters.md#parameters).

### `calibration.py compare-framing DATASET`

The labeled records. See [calibration](../learn/calibration.md#calibration).

### `calibration.py compare-framing --out`

Where the comparison goes. Required. See [calibration](../learn/calibration.md#calibration).

### `calibration.py compare-framing --threshold`

The floor both framings are compared at. Default: 0.8. See [floors](../learn/parameters.md#floors).

### `calibration.py compare-framing --diagnostic`

Accepts the synthetic fixture. See [calibration](../learn/calibration.md#calibration).

## make_battery.py

Builds the battery from the parameter definitions in `slop_candidates.py`, without API calls.

### `make_battery.py --calibration`

```sh
uv run python make_battery.py --calibration calibration-report.json
```

A validated calibration report whose floors replace the provisional ones. A report without enough human-labeled evidence is refused. Without this option, the battery is rebuilt with the reviewed provisional floors. See [calibration](../learn/calibration.md#calibration).

### `make_battery.py --out`

Where the battery goes. Default: `battery_deslop.json`. See [the battery](../learn/parameters.md#the-battery).

## corpus_floors.py

Scores large human and AI corpora with the judge, then derives one proxy floor per judged parameter. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py score`

```sh
uv run --with pyarrow python corpus_floors.py score --per-domain 1000
```

Live: scores human passages, AI outputs, and expert edits of those outputs. Needs [`OPENROUTER_API_KEY`](environment.md#OPENROUTER_API_KEY) and the downloaded corpora. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py score --out`

Where the scores go. Default: `data/external/scores/corpus.jsonl`. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py score --per-domain`

Human passages per genre. Default: 1000. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py score --concurrency`

Simultaneous judge calls. Default: 12. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py floors`

```sh
uv run python corpus_floors.py floors
```

Derives each parameter's floor: the 2nd percentile of its human scores on one half of the corpus, kept within 0.30–0.70, checked on the other half. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py floors --scores`

The scores to read. Default: `data/external/scores/corpus.jsonl`. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `corpus_floors.py floors --out`

Where the floors go. Default: `proxy_floors.json`. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).
