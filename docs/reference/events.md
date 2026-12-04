# Events

Each line of [`events.jsonl`](run-folder.md#events.jsonl) is one JSON event. Every event has:

- `kind`: one of the kinds below;
- `t`: seconds since the run started;
- `ts`: the wall-clock time, in Unix seconds.

[Run records](../learn/run-records.md#events) explains how to use them.

```jsonl
{"t": 0.0, "ts": 1796215503.1, "kind": "run_start", "schema_version": 1, "k": 12, "patience": 6, "parameters": 31}
{"t": 41.3, "ts": 1796215544.4, "kind": "try", "iteration": 1, "unit": "u0", "outcome": "semantic", "seconds": 9.8}
```

## The run

### `run_start`

Every nonempty run log starts with a single `run_start` record. Its `schema_version` identifies the event format. Messages recorded during initialization follow that header and retain their original timestamps. When a writer has an explicit reasoning setting, `writer_reasoning_effort` maps its full `provider:model` ID to the chosen level. Runs that use only defaults omit this field. The observer and native calibration replay require version 1. Generate a fresh run to inspect or replay an unversioned log.

If initialization fails, the header records the source hash. After successful initialization it includes the settings: writers, `k`, patience, polish, budget, time limit, profile, judge, the number of parameters, every floor, the meaning audit's floor, the writer failure limits, the word count, and each unit. See [the search](../learn/search.md).

### `run_end`

The end: status, `outcome_code`, success, the outcome text, elapsed seconds, rounds, judge and writer cost and calls, where the tries ended (`funnel`), each writer's statistics, and whether the text is unchanged. See [outcomes](../learn/acceptance.md#outcomes).

### `round`

One round: its number, the best failing count, its duration, and how its tries ended. See [rounds](../learn/search.md#rounds).

### `log`

A line of the run log, as `msg`. See [run records](../learn/run-records.md#events).

## Tries

### `try`

One try: round, unit, writer, focus, temperature and parent; `outcome` (`gates`, `duplicate`, `duplicate_parent`, `screened`, `semantic`, `faithful`, `scored`, `no_variant`, or a writer error); for a sentence-level try, the flagged parameter and sentence, the screen's answers, and any lost clauses the judge found; `seconds` and `stages`, the seconds spent preparing, queuing, writing, repairing, checking, auditing, scoring and re-checking; the writer's latency, tokens and finish reason; the audit questions it failed; and the parameters it fixed and broke. The `writer_calls` and `writer_ok` counts include settled writer requests and repairs within the try. A writer error keeps its HTTP status, the provider's message and the allowed rate-limit headers. See [where tries end](../learn/tries.md#where-tries-end).

### `candidate`

A try that reached scoring, with its full text, the writer's one-line change, its failing count, mean and meaning score. See [scoring](../learn/tries.md#scoring).

## The judge

### `jev_call`

One judge request: what it asked (`op`, `stage`; the sentence-level steps are `select`, `recombine`, `screen` and `lost_clause`), seconds waiting for a slot, seconds running, and cost. A failed request adds `failed`. See [the judge](../learn/writers-and-judge.md#the-judge).

### `score_evidence`

The typed records behind a scoring: one per parameter, with the raw answer, bound to the text's hash and the policy hash. See [parameters](../learn/parameters.md#how-a-parameter-is-judged).

### `semantic_audit`

One meaning audit: its stage, unit and scope, every question's probability, and the source passages it checked. See [the meaning audit](../learn/tries.md#the-meaning-audit).

### `recheck`

A near-floor re-check: each re-asked parameter's readings and the merged value. Its stage says whether it was during the search, the audit or the final validation. See [near-floor re-checks](../learn/search.md#near-floor-re-checks).

### `final_validation`

The evaluation of the assembled document: status, every parameter, and the hash it is bound to. See [final validation](../learn/acceptance.md#final-validation).

### `diagnostic_evidence`

Spans the judge located as defects in a best text, used to guide the next writers. See [a try](../learn/tries.md#a-try).

### `diagnostic_error`

A span diagnosis that failed. It guides writers only, so the run continues. See [a try](../learn/tries.md#a-try).

## Writers

### `writer_skipped`

A writer dropped for the rest of the run, with `why` (an account error, or errors in a row) and the provider's error. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

### `writers_unreachable`

A round in which no writer call got through. The record includes the round number, the streak so far, its limit, and whether it stopped the run. The observer counts this round even if the run stopped before writing the round summary. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

### `writers_exhausted`

The run stopped because it ran out of available writers. The observer uses this event when explaining a terminal writer failure. See [run verdicts](../learn/run-records.md#verdicts).

### `writers_throttled`

A round in which most writer calls were rate-limited, with the provider's `Retry-After` and the wait. It does not use up patience. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).
