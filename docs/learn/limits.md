# Limits

## The problem

A search can run for a long time on a hard text, and every round costs money. You need ways to end it that keep what it found.

## The limits

A **limit** ends a command-line run before every parameter passes:

| limit | CLI |
|---|---|
| budget | [`--budget`](../reference/cli.md#--budget) |
| round limit | [`--max-rounds`](../reference/cli.md#--max-rounds) |
| time limit | [`--time-limit`](../reference/cli.md#--time-limit) |

[Patience](search.md#patience) ends each unit that stops improving, so a command-line run also ends when every unit has run out of patience.

## App runs have no limits

A run in the app ends only when its result passes, or when you stop it. It has no budget, round limit, time limit or patience, even when the command line that opened the app names one. It does not give up on writers either:
- rounds whose writers cannot be reached are waited out;
- writers skipped after errors are tried again after two minutes, since a key or a balance can be fixed meanwhile.

When the assembled text fails [final validation](acceptance.md#final-validation), the app reopens the search instead of ending the run. It validates again once a part of the text has a new best.

An app run costs money for as long as it runs. Watch its spend in the header, and stop it by hand.

A run stopped by a limit ends as [`INCOMPLETE`](../reference/outcomes.md#INCOMPLETE), even when every unit passed: only final validation can certify a result. It still returns the safest text it has.

## Budget

The **budget** is a stopping target in dollars, for the judge and the writers together. deslopify-me checks it between rounds, so the round in progress and final validation can spend past it. It is not a cap a provider enforces. 0 means no budget.

## Time limit

The time limit counts from the start of the run. Unlike the other limits, it cuts the round in progress and drops its tries.

## Stopping by hand

- Stop after the round: [`s`](../reference/keys.md#run-stop) in the app, Ctrl-C on the command line. The tries in flight finish and count.
- Stop now: [`x`](../reference/keys.md#run-stop-now), or a second press of either. The tries in flight are dropped.

Both write the report.

Next: [run records](run-records.md), what a run leaves behind.
