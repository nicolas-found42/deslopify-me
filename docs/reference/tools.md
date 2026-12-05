# Tools

Use [Studio](../quick-start/app.md) or the [editing API](api.md) to edit text. These developer tools inspect runs, benchmark writers, or maintain the scoring policy.

## deslop-observe

Explains a run, or every text of a benchmark, from its events. [Run records](../learn/run-records.md#verdicts) explains the verdicts it gives.

### `deslop-observe report`

```sh
deslop-observe report runs/20261202-141503
```

Prints the explanation: the verdict, where every try ended, where the time went, which parameters moved, why the meaning audit rejected tries, and how each writer behaved. On a benchmark folder it summarizes every text, then each one. See [Find out why a run did not pass](../guides/why-a-run-did-not-pass.md) and [verdicts](../learn/run-records.md#verdicts).

### `deslop-observe report PATH`

A run folder, a benchmark folder, or an `events.jsonl` file. See [run records](../learn/run-records.md#the-run-folder).

### `deslop-observe report --json`

```sh
deslop-observe report runs/20261202-141503 --json
```

Prints the same explanation as JSON. See [run records](../learn/run-records.md#events).

### `deslop-observe watch`

```sh
deslop-observe watch bench/20261202-140000-oc
```

Opens the live watcher. It shows each text's status and the details for the text you choose. Use the arrow keys to choose a text. Use **f** to follow the active text, **j** and **k** to scroll its details, or **q** to close the watcher. See [watcher keys](keys.md#run-watcher), [Watch runs live](../guides/watch-runs-live.md), and [run records](../learn/run-records.md#verdicts).

### `deslop-observe watch PATH`

A run folder or a benchmark folder. See [run records](../learn/run-records.md#the-run-folder).

### `deslop-observe watch --every`

```sh
deslop-observe watch bench/20261202-140000-oc --every 2
```

The watcher refreshes once per second by default. Use `--every 0` to turn off automatic refreshes, then press **r** whenever you want an update. See [run records](../learn/run-records.md#events).

## deslop-bench

Runs deslopify-me in full, live, on a set of texts and reports what it did, including checks the run itself never saw. Results go to `bench/<timestamp>-<tag>/`. See [Run the benchmark](../guides/run-the-benchmark.md).

### `deslop-bench --set`

```sh
deslop-bench --set heldout
```

`pairs` (the sloppy side of the corpus pairs), `heldout` (the held-out texts), or `all`, the default. See [Run the benchmark](../guides/run-the-benchmark.md) and [run records](../learn/run-records.md).

### `deslop-bench --ids`

```sh
deslop-bench --set heldout --ids h-bullets,h-long-memo
```

Comma-separated case IDs from the chosen set. Each selected case runs once. See [run records](../learn/run-records.md).

### `deslop-bench --writers`

```sh
deslop-bench --writers opencode-go:deepseek-v4.1-flash,opencode-go:deepseek-v4.1-flash
```

The benchmark writer team, specified as a comma-separated list. See [the writer team](../learn/writer-team.md).

### `deslop-bench --budget`

Dollars per text. Default: 0.25. See [budget](../learn/limits.md#budget).

### `deslop-bench --k`

Tries per round for each unit. Default: 12. See [rounds](../learn/search.md#rounds).

### `deslop-bench --patience`

Rounds without a new best before a unit stops. Default: 6. See [patience](../learn/search.md#patience).

### `deslop-bench --polish`

Rounds a passing unit keeps searching. Default: 0. See [polish](../learn/search.md#polish).

### `deslop-bench --temp`

The writer temperature range, `low,high`. Default: `0.2,0.5`. See [a try](../learn/tries.md#a-try).

### `deslop-bench --parallel`

Positive number of texts processed at the same time. Default: 4. See [the writer team](../learn/writer-team.md#when-a-writer-fails).

### `deslop-bench --resume`

```sh
deslop-bench --resume bench/20261202-140000-oc
```

Resume an interrupted benchmark using its saved settings and completed stages. See [Resume a run](../guides/run-the-benchmark.md#resume-a-run) and [run records](../learn/run-records.md).

### `deslop-bench --alternate-style`

Include the frozen alternate-wording style questions. The default bundled policy runs fidelity questions only. See [Run the benchmark](../guides/run-the-benchmark.md) and [the style battery](../learn/parameters.md).

### `deslop-bench --system-file`

```sh
deslop-bench --set heldout --system-file prompts/plain.txt --tag plain
```

A writer system prompt to test instead of the built-in one. See [writers](../learn/writers-and-judge.md#writers).

### `deslop-bench --tag`

A label added to the results folder's name. See [run records](../learn/run-records.md#the-run-folder).

### `deslop-bench --tolerance`

Accepted for compatibility. Only 0 is valid. See [floors](../learn/parameters.md#floors).

### `deslop-bench --threshold`

Removed; supplying it is an error. See [the battery](../learn/parameters.md#the-battery).

## deslop-calibrate

Prepares runs for human labels, freezes the labels, and measures floors against them. It makes no API call except `compare-framing`. See [Calibrate the floors](../guides/calibrate-the-floors.md).

### `deslop-calibrate DATASET`

```sh
deslop-calibrate dataset.jsonl --out calibration-report.json --max-false-accept 0.05 --max-false-reject 0.10
```

Measures every parameter's floor on a frozen, human-labeled dataset and writes a report: each parameter's false-acceptance and false-rejection rates with intervals, reliability diagnostics, and the rate at which whole documents pass every parameter. Floors are chosen on the calibration split only. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate --out`

Where the report goes. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate --max-false-accept`

The highest acceptable share of defective texts that pass, chosen before looking at results. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate --max-false-reject`

The highest acceptable share of acceptable texts that fail. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate --confidence`

The confidence level of the intervals. Default: 0.95. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate --diagnostic`

```sh
deslop-calibrate tests/fixtures/calibration-diagnostic.jsonl --out calibration-diagnostic.json --max-false-accept 0.05 --max-false-reject 0.10 --diagnostic
```

Accepts an explicitly synthetic fixture. Its report exercises the code and never validates a floor. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate prepare`

```sh
deslop-calibrate prepare cases.jsonl --name editorial-calibration-v1 --out annotations.jsonl
```

Reads each listed run's input, result, evaluation and saved judge requests, checks their hashes and the served judge, and writes annotation records with every human label empty. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate prepare CASES`

A JSONL case manifest: one row per case with its id, document family, split, genre and run folder. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate prepare --name`

The dataset's name. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate prepare --out`

Where the annotation records go. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate freeze`

```sh
deslop-calibrate freeze annotations.jsonl --out dataset.jsonl
```

Validates the completed labels and freezes the dataset with a timestamp and a digest over the test cases. It refuses to refreeze changed test labels. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate freeze ANNOTATIONS`

The labeled annotation records. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate freeze --out`

Where the frozen dataset goes. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate plan`

```sh
deslop-calibrate plan
```

Prints the false-positive budget each parameter has, and the number of clean passages needed to show it. With 31 mandatory parameters, letting 90% of clean passages through needs each parameter's false-positive rate under 0.34%. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate plan --parameters`

The number of parameters. Default: the installed battery's. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate plan --target-pass`

The share of clean passages that should pass every parameter. Default: 0.90. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate plan --confidence`

The confidence level. Default: 0.95. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate plan --json`

Prints the plan as JSON. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate template`

```sh
deslop-calibrate template --out cases.jsonl --per-genre 40
```

Writes an empty case manifest across 12 genres, families split 60/20/20 into development, calibration and frozen test. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate template --out`

Where the manifest goes. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate template --per-genre`

Cases per genre. Default: 40. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate compare-framing`

```sh
deslop-calibrate compare-framing labeled.jsonl --out framing.json
```

Live: scores labeled records with "is this defect present?" questions and with "is the text free of it?" questions, and counts false acceptance and false rejection for each. It needs [`OPENROUTER_API_KEY`](environment.md#OPENROUTER_API_KEY) and never changes a floor. See [parameters](../learn/parameters.md#parameters).

### `deslop-calibrate compare-framing DATASET`

The labeled records. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate compare-framing --out`

Where the comparison goes. Required. See [calibration](../learn/calibration.md#calibration).

### `deslop-calibrate compare-framing --threshold`

The floor both framings are compared at. Default: 0.8. See [floors](../learn/parameters.md#floors).

### `deslop-calibrate compare-framing --diagnostic`

Accepts the synthetic fixture. See [calibration](../learn/calibration.md#calibration).

## deslop-make-battery

Rebuilds the [scoring battery](../learn/parameters.md#the-battery) from the bundled parameter definitions without API calls.

### `deslop-make-battery --calibration`

```sh
deslop-make-battery --calibration calibration-report.json
```

A validated calibration report whose floors replace the provisional ones. A report without enough human-labeled evidence is refused. Without this option, the battery is rebuilt with the reviewed provisional floors. See [calibration](../learn/calibration.md#calibration).

### `deslop-make-battery --out`

Where the battery goes. Default: `battery_deslop.json`. See [the battery](../learn/parameters.md#the-battery).

## deslop-corpus-floors

Scores large human and AI corpora with the judge, then derives one proxy floor per judged parameter. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `deslop-corpus-floors select`

```sh
deslop-corpus-floors select --out selection.jsonl
deslop-corpus-floors select --out selection-next.jsonl --previous selection.jsonl
```

Records which local MAGE and Beemo rows the scorer selects and why it excludes other rows. The JSONL records identify the source files by hash, capture the normalizer version, and include hashes and pairing for selected passages. The command runs offline. [Selection evidence](../notes/reference-corpus.md#corpus-selection) [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors select --out`

Where to write the new JSONL ledger. Required. Use a new path for each run. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors select --data`

Directory that contains the MAGE CSVs and Beemo Parquet file. Default is `data/external`. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors select --per-domain`

Maximum number of eligible MAGE passages per domain. The default is 1000. Beemo selection is independent of this setting. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors select --previous`

Path to an earlier selection ledger with the same source file hashes. Adds a comparison with the IDs, hashes, decisions and reasons for samples that entered, left or changed. The comparison includes the number of unchanged selections. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors score`

```sh
deslop-corpus-floors score --per-domain 1000
```

Scores human passages, AI outputs, and expert edits using the pinned judge. It requires the downloaded corpora and [`OPENROUTER_API_KEY`](environment.md#OPENROUTER_API_KEY) for new scores. [Corpus files and checksums](../notes/evaluation-data.md) · [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors score --out`

The score log defaults to `data/external/scores/corpus.jsonl`. It records the judge, rubric, corpus file checksums, sampling settings, and hashes of each passage and its original text. Use the same file and `--per-domain` setting to resume. Start a new file to rescore legacy evidence or changed inputs. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors score --per-domain`

Human passages per genre. Default: 1000. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `deslop-corpus-floors score --concurrency`

The maximum number of simultaneous judge calls. Use a positive number. The default is 12. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors floors`

```sh
deslop-corpus-floors floors
```

Derives each parameter's floor from the second percentile of human scores in one half of the corpus, clamps it to 0.30–0.70, and checks it on the other half. It runs offline and needs the same local corpus files, score-time manifest, and current judge and rubric. If a partial study has enough scores for the calculation, the report records both the selected and scored counts. [Where the floors come from](../learn/calibration.md#where-the-floors-come-from)

### `deslop-corpus-floors floors --scores`

The scores to read. Default: `data/external/scores/corpus.jsonl`. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).

### `deslop-corpus-floors floors --out`

Where the floors go. Default: `proxy_floors.json`. See [where the floors come from](../learn/calibration.md#where-the-floors-come-from).
