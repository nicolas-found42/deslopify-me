# Calibration

## The problem

A floor of 0.70 is a number someone chose. If it is too low, slop passes. If it is too high, good edits fail. A floor needs evidence that it separates the two on real texts.

## Where the floors come from

Each parameter's battery entry records its floor's origin:

- **proxy corpus floors** come from scoring a corpus of human and AI writing ([`deslop-corpus-floors`](../reference/tools.md#deslop-corpus-floors-floors)). The floor sits where the two separate, kept within 0.30–0.70;
- **provisional policy** floors are 0.70, TypeSafe's line for "yes", where no corpus evidence matches the question;
- [`faithful`](../reference/parameters.md#faithful) uses the meaning audit's floor, 0.55.

All of them are provisional. None has been validated against independent human labels.

## Calibration

**Calibration** tests floors against human-labeled texts. It keeps three separate splits of documents: the development split to write the rubric, the calibration split to choose floors, and the frozen test split to evaluate them. All variants of one original stay in one split.

You choose the acceptable false-acceptance and false-rejection rates before looking at results. If looking at the frozen test leads to a new rubric or prompt, that test becomes development data, and a new frozen test is needed. [`deslop-calibrate`](../reference/tools.md#deslop-calibrate-DATASET) reports each parameter's error rates with intervals, and the rate at which whole documents pass every parameter at once. Only a report with enough evidence can produce a validated battery with [`deslop-make-battery`](../reference/tools.md#deslop-make-battery---calibration).

::: aside Changing the judge
A calibration belongs to one judge, rubric, battery and scoring client. The Rust command can prepare recorded native runs and historical runs recorded by the SDK. Each dataset uses a single client identity and version. Changing the judge with [`--jev-model`](../reference/cli.md#--jev-model) also changes the scoring configuration.
:::

[Calibrate the floors](../guides/calibrate-the-floors.md) runs the workflow.
