# Calibrate the floors

The end result: a battery whose floors are validated against independent human labels, or a report that says the evidence is not yet enough.

This guide assumes [calibration](../learn/calibration.md). The full data contract is in the [calibration notes](../notes/calibration.md).

## Plan the sample size

```sh
deslop-calibrate plan
```

[`deslop-calibrate plan`](../reference/tools.md#deslop-calibrate-plan) prints how many clean passages it takes to show each parameter's false-positive rate is low enough. With 31 mandatory parameters, that is about 880 clean passages with no failures.

## Collect cases

```sh
deslop-calibrate template --out cases.jsonl --per-genre 40
```

[`deslop-calibrate template`](../reference/tools.md#deslop-calibrate-template) writes an empty manifest across 12 genres, split into development, calibration and frozen test. For each case, paste a real human passage, run deslopify-me on it, and put the run folder in `run_dir`.

## Prepare the runs for labels

```sh
deslop-calibrate prepare cases.jsonl --name editorial-calibration-v1 --out annotations.jsonl
```

[`deslop-calibrate prepare`](../reference/tools.md#deslop-calibrate-prepare) checks each run's evidence and writes records with every human label empty.

For a native run, keep the complete run folder, including `requests/`. Preparation checks the saved requests, typed replies, returned text and final scores. Historical runs recorded by the SDK can form a separate dataset. Both use the same pinned judge, and each dataset retains its client's identity.

## Label and freeze

At least two reviewers label every parameter for every record, without seeing the judge's scores, and settle disagreements. Then freeze the labels before choosing any floor:

```sh
deslop-calibrate freeze annotations.jsonl --out dataset.jsonl
```

## Choose the error rates, then measure

Choose the error rates first, as [calibration](../learn/calibration.md#calibration) requires:

```sh
deslop-calibrate dataset.jsonl --out calibration-report.json --max-false-accept 0.05 --max-false-reject 0.10
```

[`deslop-calibrate DATASET`](../reference/tools.md#deslop-calibrate-DATASET) chooses floors on the calibration split and evaluates them on the frozen test without changing them.

## Promote the floors

```sh
deslop-make-battery --calibration calibration-report.json
```

[`deslop-make-battery --calibration`](../reference/tools.md#deslop-make-battery---calibration) refuses a report without enough evidence.

For native reports, promotion reopens the frozen dataset and its run evidence. Keep their relative paths intact when moving the files for review.
