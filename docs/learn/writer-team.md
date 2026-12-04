# The writer team

## The problem

Writers fail in ordinary ways: a key is wrong, a balance runs out, a provider rate-limits. A run should not stop for one bad writer, and it should not count a writer's spend as free because nobody priced it.

## Writers and providers

A writer is written `provider:model`, for example `groq:openai/gpt-oss-20b`. A bare model id is an OpenRouter model. Each [provider](../reference/providers.md) reads its key from the environment. Open **Writer team** in Setup to see or change the team. At the command line, use [`--writers`](../reference/cli.md#--writers).

The **writer team** is the list of writers. A model listed twice is two writers, so it writes two shares of every round's tries.

## Reasoning effort

Open **Writer team**, select a writer with the arrow keys and press **e**. Choose the amount of thinking the model should do before it answers. Press Enter to save or Esc to keep the previous setting. The fallback writer has its own effort control. All copies of the same provider and model share one choice, including a matching fallback.

**Default** keeps the app’s existing settings for that model. The menu lists named levels or an on/off switch according to the model. For an older saved model, **Check effort** looks up the choices when you ask. Models with no exposed control keep their default. More thinking can take longer and use more billed output tokens. **Test team** uses the saved effort and can incur a provider charge. An error from an explicitly requested effort is visible in the test result. The fixed TypeSafe Jev judge uses a separate scoring API.

## Prices

Every writer needs a known price, because the run must count what it spends. A provider reports the cost of each call, bills tokens at a listed price, or charges a flat plan, shown as "plan". [Reference: providers](../reference/providers.md) says which.

A run refuses a model with no known price until you give one with [`--price`](../reference/cli.md#--price). **Test team** still tries it, because a test is not part of a run's spend. `=free` counts it as free. `=skip` leaves its spend out of the cost estimate on purpose, and the report marks it "not counted".

## When a writer fails

- An account error (HTTP 401, 402, 403 or 404, or a balance or plan error) skips the writer at once. The run continues on the others.
- Three errors in a row, for each copy of a writer on the team, skip it too.
- A rate limit delays the round. deslopify-me waits as long as the provider's `Retry-After` asks, up to two minutes. Such a round does not use up [patience](search.md#patience).
- If all writers are skipped, the editor waits and retries them.

Each skip is recorded with the provider's own message.

The app remembers the last team in the [settings file](../reference/run-folder.md#settings.json).

Next: [limits](limits.md), the ways a run ends early.
