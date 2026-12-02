# Acceptance

## The problem

Every unit can pass on its own while the document fails as a whole. Two units can open with the same move, or a caveat in one unit can vanish from the document's balance. A passing search is not yet a passing result.

## Final validation

**Final validation** assesses the assembled document. When every unit has a passing best text, code rejoins the units with their separators and runs:

- the content gates on the whole document;
- a fresh reading of all 31 parameters on the whole document, with near-floor re-checks;
- a document meaning audit. It asks only what no unit audit covered when every unit passed its own: relationships across passages, the document's scope, and citations.

The evidence is bound to the SHA-256 hash of the exact text returned. A changed byte would need a new validation.

## Outcomes

The **outcome** says what the run proved:

| outcome | means |
|---|---|
| [`PASS`](../reference/outcomes.md#PASS) | every parameter, the content gates and the meaning audit passed on the returned document |
| [`FAIL`](../reference/outcomes.md#FAIL) | final validation measured a failure on the assembled document |
| [`INCOMPLETE`](../reference/outcomes.md#INCOMPLETE) | the run ended before final validation could decide: patience, a limit or a stop ended the search, an answer was invalid, or an error ended the run |
| [`NO_EDITABLE_CONTENT`](../reference/outcomes.md#NO_EDITABLE_CONTENT) | the document held only [frozen units](units.md#frozen-units) and is returned unchanged |

A missing or malformed answer is never read as approval.

## What a run returns

A run always returns the safest text it has. That is the validated document after a [`PASS`](../reference/outcomes.md#PASS). Otherwise it is the best text that passed the meaning audit, or the original. A text that failed the meaning audit is never returned. A runtime error writes nothing over an output file.

The CLI's [exit status](../reference/outcomes.md#exit-status) follows the outcome.

::: aside The mean
The run screen and the report show a mean score. It describes the text and approves nothing. [`--target-grade`](../reference/cli.md#--target-grade) only aims polishing after every floor passes.
:::

Next: [profiles](profiles.md), the context the judge and writers get.
