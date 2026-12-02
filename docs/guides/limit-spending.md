# Limit what a run spends

The end result: a run that stops near a dollar amount or a time, and still returns its safest text.

This guide assumes [limits](../learn/limits.md) and [prices](../learn/writer-team.md#prices).

## Set a budget

```sh
uv run deslop.py draft.md --budget 0.10 -o edited.md
```

[`--budget`](../reference/cli.md#--budget) stops the run before the next round once the judge and writers have spent ten cents. [Budget](../learn/limits.md#budget) explains why a run can spend a little past it.

## Bound the rounds or the time as well

```sh
uv run deslop.py draft.md --budget 0.10 --max-rounds 5 --time-limit 10m -o edited.md
```

[`--max-rounds`](../reference/cli.md#--max-rounds) and [`--time-limit`](../reference/cli.md#--time-limit) end the run, whichever comes first.

## Make each round cheaper

```sh
uv run deslop.py draft.md --k 6 --writers deepseek/deepseek-v4-flash -o edited.md
```

[`--k`](../reference/cli.md#--k) sets the tries per round for each unit. Fewer tries cost less per round and find a passing edit more slowly.

## Read what it spent

The CLI prints the cost after the run. The [report](../reference/run-folder.md#report.md) splits it between the judge and each writer. [Prices](../learn/writer-team.md#prices) explains "not counted" and "plan".
