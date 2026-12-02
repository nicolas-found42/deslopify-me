# Calibrate the floors

The end result: a battery whose floors are validated against independent human labels, or a report that says the evidence is not yet enough.

This guide assumes [calibration](../learn/calibration.md). The full data contract is in the [calibration notes](../notes/calibration.md).

## Plan the sample size

```sh
uv run python calibration.py plan
```

[`calibration.py plan`](../reference/tools.md#calibration.py-plan) prints how many clean passages it takes to show each parameter's false-positive rate is low enough. With 31 mandatory parameters, that is about 880 clean passages with no failures.

## Collect cases

```sh
uv run python calibration.py template --out cases.jsonl --per-genre 40
```

[`calibration.py template`](../reference/tools.md#calibration.py-template) writes an empty manifest across 12 genres, split into development, calibration and frozen test. For each case, paste a real human passage, run deslopify-me on it, and put the run folder in `run_dir`.

## Prepare the runs for labels

```sh
uv run python calibration.py prepare cases.jsonl --name editorial-calibration-v1 --out annotations.jsonl
```

[`calibration.py prepare`](../reference/tools.md#calibration.py-prepare) checks each run's evidence and writes records with every human label empty.

## Label and freeze

At least two reviewers label every parameter for every record, without seeing the judge's scores, and settle disagreements. Then freeze the labels before choosing any floor:

```sh
uv run python calibration.py freeze annotations.jsonl --out dataset.jsonl
```

## Choose the error rates, then measure

Choose the error rates first, as [calibration](../learn/calibration.md#calibration) requires:

```sh
uv run python calibration.py dataset.jsonl --out calibration-report.json --max-false-accept 0.05 --max-false-reject 0.10
```

[`calibration.py DATASET`](../reference/tools.md#calibration.py-DATASET) chooses floors on the calibration split and evaluates them on the frozen test without changing them.

## Promote the floors

```sh
uv run python make_battery.py --calibration calibration-report.json
```

[`make_battery.py --calibration`](../reference/tools.md#make_battery.py---calibration) refuses a report without enough evidence.
