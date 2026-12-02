# Run the benchmark

The end result: a table of how deslopify-me did on a fixed set of texts, with checks the runs themselves never saw.

This guide assumes [run records](../learn/run-records.md) and [the writer team](../learn/writer-team.md). The benchmark makes live calls and costs money.

## Run the held-out texts

```sh
uv run python bench.py --set heldout --tag baseline
```

[`bench.py --set`](../reference/tools.md#bench.py---set) chooses the texts. Each text runs with a budget of $0.25 ([`bench.py --budget`](../reference/tools.md#bench.py---budget)). Results go to `bench/<timestamp>-baseline/`.

## Compare a writer team

```sh
uv run python bench.py --set heldout --writers opencode-go:deepseek-v4.1-flash,opencode-go:deepseek-v4.1-flash --tag oc
```

Keep the set and the budget the same between runs, and change one thing.

## Read the summary

`summary.md` has one row per text: its verdict, whether it passed, parameters passing before and after, mean scores, held-out checks, words in and out, rounds, seconds and cost. It counts passes over valid runs separately; see [verdicts](../learn/run-records.md#verdicts).

## Find out why a text failed

```sh
uv run python observe.py report bench/20261202-140000-oc
```

See [Find out why a run did not pass](why-a-run-did-not-pass.md).
