# The writer team

## The problem

Writers fail in ordinary ways: a key is wrong, a balance runs out, a provider rate-limits. A run should not stop for one bad writer, and it should not count a writer's spend as free because nobody priced it.

## Writers and providers

Use `provider:model` to identify a writer, for example `groq:openai/gpt-oss-20b`. A model ID without a provider refers to OpenRouter. See the [provider reference](../reference/providers.md) for setup. In Studio, choose and configure writers under **Your helpers**. API callers can supply a [team](../reference/api.md#start-a-run) in the run request.

The **writer team** is the list of writers. A model listed twice is two writers, so it writes two shares of every round's tries.

## Reasoning effort

In step 2 of the app, choose a level under **Thinking** on the helper's card: the amount of thinking the model should do before it answers. The backup helper, the fallback writer, has its own control. All copies of the same provider and model share one choice, including a matching fallback.

**Default** keeps the app’s existing settings for that model. The menu lists named levels or an on/off switch according to the model. For an older saved model, **Check thinking levels** looks up the choices when you ask. Models with no exposed control keep their default. More thinking can take longer and use more billed output tokens. **Test my helpers** uses the saved effort and can incur a provider charge. An error from an explicitly requested effort is visible in the test result. The fixed TypeSafe Jev judge uses a separate scoring API.

## Prices

Studio uses prices to track what a run spends. A provider can report the cost of each call, bill tokens at a listed price, or charge a flat rate for a plan. See the [provider reference](../reference/providers.md) for how each provider bills.

For a helper with no known price, choose **Enter price** to supply its read and write prices in dollars per million tokens. **It's free** counts its cost as zero. **Leave cost out** excludes the helper from the estimate, and your provider may still charge for it. You can also set prices in the [run request](../reference/api.md#start-a-run). **Test my helpers** can test a helper before you price it. Providers may charge for the test, which takes place before the run.

## When a writer fails

- An account error (HTTP 401, 402, 403 or 404, or a balance or plan error) skips the writer at once. The run continues on the others.
- Three errors in a row, for each copy of a writer on the team, skip it too.
- A rate limit delays the round. deslopify-me waits as long as the provider's `Retry-After` asks, up to two minutes. Such a round does not use up [patience](search.md#patience).
- If all writers are skipped, the editor waits and retries them.

Each skip is recorded with the provider's own message.

The app remembers the last team in the [settings file](../reference/run-folder.md#settings.json).

Next: [limits](limits.md), the ways a run ends early.
