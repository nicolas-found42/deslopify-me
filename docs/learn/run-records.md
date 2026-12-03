# Run records

## The problem

A run that did not pass gives no reason on its own. A run whose writers were all rate-limited returns the text unchanged, which looks like a deslopping failure but measures nothing. You need to see what happened inside a run.

## The run folder

Every run writes a **run folder**, `runs/<timestamp>/` by default ([`--out-dir`](../reference/cli.md#--out-dir)). It holds the input, the result, the report, the scores and every try. [Reference: the run folder](../reference/run-folder.md) lists each file.

The run folder contains the text you submitted, and so do the requests sent to the judge and writers.

## Events

[`events.jsonl`](../reference/run-folder.md#events.jsonl) records every step of the run as one **event** per line. A [`try`](../reference/events.md#try) event, for example, says where one try ended and how long each stage took; [`run_end`](../reference/events.md#run_end) holds the outcome. [Reference: events](../reference/events.md) lists every kind.

## Verdicts

A run's **verdict** says whether it measured any editing at all:

- **valid**: the writers got through;
- **degraded**: more than 20% of writer calls failed, a writer was skipped, or a round got no call through;
- **invalid**: no writer call succeeded, or the run ended because the writers were unavailable. Its result says nothing about editing.

The engine records writer unavailability explicitly. Cancelling a round does not by itself count as a writer outage.

[`deslop-observe report`](../reference/tools.md#deslop-observe-report) reads the events and gives the verdict first. [Find out why a run did not pass](../guides/why-a-run-did-not-pass.md) walks through it.

Next: [calibration](calibration.md), where the floors come from.
