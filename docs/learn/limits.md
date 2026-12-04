# Limits

## The problem

A search can run for a long time on a hard text, and every round costs money. You need ways to end it that keep what it found.

## App runs have no limits

The editor keeps searching until the full document passes or you stop it. File and pipe runs use the same policy. A failed final check reopens the search. If writers are temporarily unavailable, the editor waits and retries. Provider or judge errors that prevent evaluation are reported as errors.

## Budget

The app shows estimated spend as it runs. To bound charges, use the spending controls on your provider account.

## Stopping by hand

- Stop after the round: [`⌘.`](../reference/keys.md#app-cmd+period) in the app, Ctrl-C on the command line. The tries in flight finish and count.
- Stop now: **Stop now and keep the best version** in the app, or a second Ctrl-C on the command line. The tries in flight are dropped.

Both write the report.

Next: [run records](run-records.md), what a run leaves behind.
