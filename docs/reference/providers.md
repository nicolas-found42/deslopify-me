# Providers

A writer is written `provider:model`. [The writer team](../learn/writer-team.md#writers-and-providers) explains providers and prices.

```sh
deslop draft.md --writers groq:openai/gpt-oss-20b,ollama:deepseek-v4.1-flash,mistralai/mistral-nemo
```

| provider | key | billed |
|---|---|---|
| `openrouter` | [`OPENROUTER_API_KEY`](environment.md#OPENROUTER_API_KEY) | the cost OpenRouter reports |
| `groq` | [`GROQ_API_KEY`](environment.md#GROQ_API_KEY) | tokens × Groq's listed price |
| `zai-coding` | [`ZAI_API_KEY`](environment.md#ZAI_API_KEY) | flat plan |
| `ollama` | [`OLLAMA_CLOUD_API_KEY`](environment.md#OLLAMA_CLOUD_API_KEY) | flat plan |
| `opencode-go` | [`OPENCODE_API_KEY`](environment.md#OPENCODE_API_KEY) | flat plan |
| `ollama-local` | local server | local |

## CLI writers

Install the CLI and make it available on your PATH. In the writer picker, select the provider and choose **CLI default model** or one of the models the CLI serves. Antigravity (`agy models`), OpenCode (`opencode models`) and Muse Code (`muse exec --list-models`) print their lists. Codex, Kimi Code and Mistral Vibe keep theirs in `~/.codex/models_cache.json`, `~/.kimi-code/config.toml` and `~/.vibe/model_catalog_cache.json`; run the CLI once to fill them. Claude Code has no list: the picker offers its `fable`, `opus`, `sonnet` and `haiku` aliases, which pick the latest model of each family, plus any extra models saved for your account. For a model missing from a list, type its ID in **Find a model** and choose the **Use** button that appears below it. From the command line, pass a spec such as `--writers chatgpt:default,claude:sonnet`. **Test my helpers** checks the selected model and displays the CLI sign-in step when authentication is required. CLI account charges are outside the app's cost estimate.

Claude and ChatGPT use the subscription sign-ins saved by Claude Code and Codex. Use `claude:default` and `chatgpt:default` for their default models, or specify a model ID. `codex` is also accepted as the writer prefix for ChatGPT. Kimi Code uses the npm build and Node.js to read the draft from stdin.

## Context and list prices

The picker shows each model's context limit and price when its provider reports them:

| provider | context and price from |
|---|---|
| `openrouter`, `groq` | the model listing: context and per-token price |
| `opencode-go` | the model listing: context and list price |
| `ollama` | the model listing's `models` array: context only |
| `ollama-local` | each model's `/api/show` details: the model's maximum context, which can exceed what your server allocates |
| `claude` | `~/.claude.json`: list prices for the saved extra models; a `[1m]` model has a 1M-token context |
| `codex` | `~/.codex/models_cache.json`: context |
| `kimi` | `~/.kimi-code/config.toml`: context |
| `vibe` | `~/.vibe/model_catalog_cache.json`: context |
| `opencode` | `opencode api GET /api/model`: context and list price |

`zai-coding`, `antigravity` and `muse` report neither. For plan and CLI models, list prices show how costly a model is relative to others; your plan or CLI account sets what you pay, and the app's cost estimate leaves them out.

## Local models

Start Ollama before opening the picker. `ollama-local` uses the server's `/v1` endpoint on port 11434. Use `ollama` or `ollama-cloud` for Ollama Cloud.

## Missing prices

For metered API models without a listed price, use **Set price** to enter the rates or explicitly leave the cost out. On the command line, use `--price provider:model=INPUT,OUTPUT` or `--price provider:model=skip`.

## Providers

### `openrouter`

OpenRouter. It also serves the judge, so its key is always required. Each call reports its own cost. OpenRouter writer requests include a price cap. See [prices](../learn/writer-team.md#prices).

### `groq`

Groq. Billed as tokens times the price in Groq's model listing. At most 4 simultaneous calls to one model. See [prices](../learn/writer-team.md#prices).

### `zai-coding`

Z.ai's Coding Plan, a flat subscription. Z.ai licenses the plan for coding tools: check its terms before using it for other work. See [prices](../learn/writer-team.md#prices).

### `ollama`

Ollama Cloud, a flat plan. When you open reasoning settings for an unfamiliar model, the app requests its thinking options from Ollama’s model details endpoint. See [prices](../learn/writer-team.md#prices).

### `opencode-go`

OpenCode Go, a flat subscription with 5-hour, weekly and monthly usage limits. Each writer sends its own stable session ID. See [when a writer fails](../learn/writer-team.md#when-a-writer-fails).

### `ollama-local`

Ollama on port 11434. Use the model tag shown by `ollama list`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `claude`

Uses your Claude subscription through Claude Code. If prompted to sign in, run `claude auth login --claudeai`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `codex`

Uses your ChatGPT subscription through Codex CLI. If prompted to sign in, run `codex login` and choose **Sign in with ChatGPT**. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `kimi`

Kimi Code. If prompted to sign in, run `kimi login`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `antigravity`

Antigravity CLI. If prompted to sign in, run `agy` and follow the sign-in instructions. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `opencode`

OpenCode CLI. If prompted to sign in, run `opencode auth login` and connect the selected model’s provider. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `muse`

Muse Code. If prompted to sign in, run `muse login`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `vibe`

Mistral Vibe. If prompted to sign in, run `vibe --setup` and follow the sign-in instructions. See [the writer team](../learn/writer-team.md#writers-and-providers).
