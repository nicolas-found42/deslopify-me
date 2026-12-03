# Providers

A writer is written `provider:model`. [The writer team](../learn/writer-team.md#writers-and-providers) explains providers and prices.

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,ollama:deepseek-v4.1-flash,mistralai/mistral-nemo
```

| provider | key | billed |
|---|---|---|
| `openrouter` | [`OPENROUTER_API_KEY`](environment.md#OPENROUTER_API_KEY) | the cost OpenRouter reports |
| `groq` | [`GROQ_API_KEY`](environment.md#GROQ_API_KEY) | tokens × Groq's listed price |
| `zai` | [`ZAI_API_KEY`](environment.md#ZAI_API_KEY) | tokens × Z.ai's published price |
| `zai-coding` | [`ZAI_API_KEY`](environment.md#ZAI_API_KEY) | flat plan |
| `ollama` | [`OLLAMA_CLOUD_API_KEY`](environment.md#OLLAMA_CLOUD_API_KEY) | flat plan |
| `meta` | [`META_MUSE_API_KEY`](environment.md#META_MUSE_API_KEY) | tokens × Meta's published price |
| `opencode-go` | [`OPENCODE_API_KEY`](environment.md#OPENCODE_API_KEY) | flat plan |

## Providers

### `openrouter`

OpenRouter. It also serves the judge, so its key is always required. Each call reports its own cost. OpenRouter writer requests include a price cap. See [prices](../learn/writer-team.md#prices).

### `groq`

Groq. Billed as tokens times the price in Groq's model listing. At most 4 simultaneous calls to one model. See [prices](../learn/writer-team.md#prices).

### `zai`

Z.ai's pay-as-you-go API. It needs a balance. Prices come from Z.ai's published list, recorded with their verification dates in the [provider configuration](../../rust/providers.rs). See [prices](../learn/writer-team.md#prices).

### `zai-coding`

Z.ai's Coding Plan, a flat subscription. Z.ai licenses the plan for coding tools: check its terms before using it for other work. See [prices](../learn/writer-team.md#prices).

### `ollama`

Ollama Cloud, a flat plan. When you open reasoning settings for an unfamiliar model, the app requests its thinking options from Ollama’s model details endpoint. See [prices](../learn/writer-team.md#prices).

### `meta`

The Meta Model API. Prices come from Meta's published list, recorded in the [provider configuration](../../rust/providers.rs). See [prices](../learn/writer-team.md#prices).

### `opencode-go`

OpenCode Go, a flat subscription with 5-hour, weekly and monthly usage limits. Each writer sends its own stable session ID. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).
