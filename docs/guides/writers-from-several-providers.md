# Use writers from several providers

The end result: a writer team that mixes providers, with every writer's spend counted or explicitly left out.

This guide assumes [the writer team](../learn/writer-team.md).

## Export each provider's key

Each provider reads its own key from the environment. Add them to `~/.zshenv`:

```sh
export GROQ_API_KEY=...
export OLLAMA_CLOUD_API_KEY=...
```

[Reference: providers](../reference/providers.md) lists each provider's key.

## List the writers

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,ollama:deepseek-v4.1-flash,deepseek/deepseek-v4-flash
```

[`--writers`](../reference/cli.md#--writers) takes `provider:model` specs, as [the writer team](../learn/writer-team.md#writers-and-providers) describes. In the app, press [`⌘N`](../reference/keys.md#app-cmd+n) to pick models from each provider's live list.

## Give more tries to one writer

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,groq:openai/gpt-oss-20b,deepseek/deepseek-v4-flash
```

Here the Groq model is listed twice, so it writes two of every three tries.

## Price a model with no known price

```sh
deslop draft.md --writers groq:some-model --price groq:some-model=0.10,0.50
```

[`--price`](../reference/cli.md#--price) gives its dollars per million input and output tokens, or `=free` or `=skip`; see [prices](../learn/writer-team.md#prices). In the app, choose **Change** next to the helper's price.

## Test the team before a run

In the app, press [`⌘T`](../reference/keys.md#app-cmd+t). Each writer gets one tiny request, and each helper card shows whether it works and the provider's reason when it does not.

## The complete command

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,groq:openai/gpt-oss-20b,ollama:deepseek-v4.1-flash -o edited.md
```
