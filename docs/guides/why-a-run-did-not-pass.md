# Find out why a run did not pass

The end result: you know whether the run measured anything, which parameters blocked it, and where its tries ended.

This guide assumes [run records](../learn/run-records.md), [tries](../learn/tries.md) and [the search](../learn/search.md).

## Read the verdict first

```sh
uv run python observe.py report runs/20261202-141503
```

[`observe.py report`](../reference/tools.md#observe.py-report) starts with the [verdict](../learn/run-records.md#verdicts) and its reasons, which name the writer and the error. An invalid run says nothing about deslopping, so fix the writers first and run again.

## Find the blocking parameters

The report lists each parameter that still fails, with its score and floor. A score within 0.05 of its floor was [re-checked](../learn/search.md#near-floor-re-checks) and stayed under. The run's [`report.md`](../reference/run-folder.md#report.md) has the scores before and after.

## See where the tries ended

The report counts where tries ended. Read it as a diagnosis:

| most tries end as | it points to |
|---|---|
| `gates` | writers change protected material or numbers |
| `duplicate` | writers return the text unchanged; see [where tries end](../learn/tries.md#where-tries-end) |
| `semantic` | edits drop or change a claim; the report lists the audit questions that failed most |
| writer errors | the provider, not the text, limited the run |

## Look at single tries

```sh
uv run python observe.py report runs/20261202-141503 --json
```

[`--json`](../reference/tools.md#observe.py-report---json) prints the same analysis as data. For one try's full record, read its [`try`](../reference/events.md#try) event in [`events.jsonl`](../reference/run-folder.md#events.jsonl): its stage timings, the audit questions it failed, and the parameters it fixed and broke.

## Change one thing and run again

- Writers unavailable: test the team, change providers, or wait out the rate limit.
- A word the judge flags is a term of art: [keep it](keep-a-flagged-word.md).
- The run hit a [limit](../learn/limits.md): raise [`--budget`](../reference/cli.md#--budget), [`--max-rounds`](../reference/cli.md#--max-rounds) or [`--patience`](../reference/cli.md#--patience).
