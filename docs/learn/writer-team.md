# The writer team

## The problem

Writers fail in ordinary ways: a key is wrong, a balance runs out, a provider rate-limits. A run should not stop for one bad writer, and it should not count a writer's spend as free because nobody priced it.

## Writers and providers

A writer is written `provider:model`, for example `groq:openai/gpt-oss-20b`. A bare model id is an OpenRouter model. Each [provider](../reference/providers.md) reads its key from the environment. Open **Writer team** in Setup to see or change the team. At the command line, use [`--writers`](../reference/cli.md#--writers).

The **writer team** is the list of writers. A model listed twice is two writers, so it writes two shares of every round's tries.

## Prices

Every writer needs a known price, because the run must count what it spends. A provider reports the cost of each call, bills tokens at a listed price, or charges a flat plan, shown as "plan". [Reference: providers](../reference/providers.md) says which.

A model with no known price is refused until you give one with [`--price`](../reference/cli.md#--price). `=free` counts it as free. `=skip` leaves its spend out of the cost estimate on purpose, and the report marks it "not counted".

## When a writer fails

- An account error (HTTP 401, 402, 403 or 404, or a balance or plan error) skips the writer at once. The run continues on the others.
- Three errors in a row, for each copy of a writer on the team, skip it too.
- A rate limit delays the round. deslopify-me waits as long as the provider's `Retry-After` asks, up to two minutes. Such a round does not use up [patience](search.md#patience).
- If all writers are skipped, the editor waits and retries them.

Each skip is recorded with the provider's own message.

::: aside Reasoning and rejected request fields
Providers other than OpenRouter get reasoning switched off where they have a switch for it. A request field a provider rejects is dropped once and remembered for the run. OpenRouter requests are never altered, because their price cap rides in the same field.
:::

The app remembers the last team in the [settings file](../reference/run-folder.md#settings.json).

Next: [limits](limits.md), the ways a run ends early.
