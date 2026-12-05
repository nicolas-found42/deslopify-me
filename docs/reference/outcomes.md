# Outcomes and exit status

A run ends with one outcome code, recorded in [`run_end`](events.md#run_end), [`evaluation.json`](run-folder.md#evaluation.json) and the report. [Acceptance](../learn/acceptance.md#outcomes) explains what each proves.

## Outcome codes

### `PASS`

The returned document passed final validation. The CLI exits 0. See [final validation](../learn/acceptance.md#final-validation).

### `FAIL`

Final validation found a problem in the assembled document. The editor resumes the search. Bounded benchmark and historical runs can end here. See [outcomes](../learn/acceptance.md#outcomes) and [what a run returns](../learn/acceptance.md#what-a-run-returns).

### `INCOMPLETE`

The run ended before final validation could decide. The CLI exits 1. See [outcomes](../learn/acceptance.md#outcomes) and [limits](../learn/limits.md#stopping-by-hand).

### `NO_EDITABLE_CONTENT`

The document held only protected material and is returned unchanged; no parameter is reported as measured. The CLI exits 1. See [frozen units](../learn/units.md#frozen-units).

## Exit status

| status | means |
|---|---|
| 0 | `PASS` |
| 1 | any other outcome, or a run that ended in an error |
| 2 | the run could not start: an empty input, an unreadable file, an invalid option, or a writer without a price |

The [offline check endpoint](api.md#check-an-edit) returns an exact-preservation report.

## Run status

The app and [`run_end`](events.md#run_end) also carry a status: `done` after final validation, `stopped` after a user stop or a benchmark limit, and `error` when an exception ended it. The outcome code, not the status, says whether the result passed.
