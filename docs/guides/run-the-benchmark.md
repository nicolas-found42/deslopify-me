# Run the benchmark

The benchmark runs deslopify-me on a fixed set of texts and uses separate questions to check the outputs. It makes live calls and costs money. See [run records](../learn/run-records.md) and [the writer team](../learn/writer-team.md).

## Run the held-out texts

```sh
deslop-bench --set heldout --tag baseline
```

[`--set`](../reference/tools.md#deslop-bench---set) chooses the texts. To run a subset, pass `--ids h-bullets,h-long-memo`. Every ID must belong to the chosen set. `--parallel` must be positive. Each editor gets a [budget](../reference/tools.md#deslop-bench---budget) of $0.25 per text by default. Holdout calls incur a separate cost. Results go to `bench/<timestamp>-baseline/`.

## Compare a writer team

```sh
deslop-bench --set heldout --writers opencode-go:deepseek-v4.1-flash,opencode-go:deepseek-v4.1-flash --tag oc
```

Keep the set and the budget the same between runs, and change one thing. The bundled policy has no alternate style questions by default. Add `--alternate-style` for the frozen alternate-wording diagnostic. Both modes use the separate fidelity questions. See [calibration](../notes/calibration.md) for how to evaluate decision floors on independent labels.

## Resume a run

```sh
deslop-bench --resume bench/20261202-140000-oc
```

Use the same binary, working directory and provider configuration. `manifest.json` records the selected case IDs, binary and input hashes, configured writers and judge, policy and prompt hashes, and planned holdout questions. Resume uses these settings and checks for changes before sending requests.

Each case's `progress.json` checkpoints its edit and individual holdout batches. Resume skips recorded work and recovers edits with complete native run artifacts. An interrupted stage without a recoverable result remains in the record as uncertain. Its retry can incur another charge. Each enrolled case still counts once. Edit retries keep their artifacts in `edit-attempt-N/` inside the case directory.

## Read the summary

`results.json` contains the edited rows before holdout begins. The final file adds holdout results and aggregate counts. `summary.md` gives the final comparison. [`deslop-observe report`](../reference/tools.md#deslop-observe-report) reads the current checkpoints while a run is in progress or interrupted.

- **Planned** counts the cases in the manifest. **Attempted** counts cases that began editing. **Answered** counts cases with at least one returned fidelity answer. **Valid** counts cases whose edit has a valid [run verdict](../learn/run-records.md#verdicts). **Comparable** counts valid cases with all their planned holdout questions evaluated.
- **Exact unchanged** compares the input and output bytes. **Trimmed unchanged** ignores surrounding whitespace. **Kept** tracks how many input words remain in order. A source fallback records that editing returned the original without a successful decision.
- **Recorded cost** separates editing, holdout and the combined amount. Calls with missing usage and interrupted attempts are listed separately. Recorded cost can omit charges for those calls. Counts refer to benchmark requests. The provider client may retry an HTTP request within a call.
- An unavailable metric has a JSON `null` value, a reason and a question count. Missing alternate style questions leave the fidelity counts intact.

## Find out why a text failed

```sh
deslop-observe report bench/20261202-140000-oc
deslop-observe report bench/20261202-140000-oc --json
```

The report includes the editing and holdout stage for every enrolled case. See [Find out why a run did not pass](why-a-run-did-not-pass.md).
