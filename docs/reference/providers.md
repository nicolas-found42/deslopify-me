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
| `deepseek` | `DEEPSEEK_API_KEY` | tokens × configured price |
| `openai` | `OPENAI_API_KEY` | tokens × configured price |
| `anthropic` | `ANTHROPIC_API_KEY` | tokens × configured price |
| `mistral` | `MISTRAL_API_KEY` | tokens × configured price |
| `opencode-console` | `OPENCODE_API_KEY` | tokens × configured price |
| `ollama-local`, `lmstudio`, `llamacpp` | local server | local |
| `custom` | optional `DESLOP_CUSTOM_API_KEY` | tokens × configured price |

## CLI writers

Install the CLI and make it available on your PATH. In the writer picker, select the provider and choose **CLI default model**, or type a model ID in **Find a model** and choose **Use typed model ID** from the F1 menu. From the command line, pass a spec such as `--writers chatgpt:default,claude:sonnet`. Test writers checks the selected model and displays the CLI sign-in step when authentication is required. CLI account charges are outside the app's cost estimate.

Claude and ChatGPT use the subscription sign-ins saved by Claude Code and Codex. Use `claude:default` and `chatgpt:default` for their default models, or specify a model ID. `codex` is also accepted as the writer prefix for ChatGPT. Kimi Code uses the npm build and Node.js to read the draft from stdin.

## Local and custom APIs

Start your local server before opening the picker. Default ports are 11434 for `ollama-local`, 1234 for `lmstudio`, and 8080 for `llamacpp`. Each uses the server's `/v1` endpoint. Use `ollama` or `ollama-cloud` for Ollama Cloud.

For a different OpenAI-compatible server, set `DESLOP_CUSTOM_BASE_URL` to its API base URL and optionally set `DESLOP_CUSTOM_API_KEY`. Add the model by ID if the server lacks a model catalog. For metered API models without a listed price, use **Set price** to enter the rates or explicitly leave the cost out. On the command line, use `--price provider:model=INPUT,OUTPUT` or `--price provider:model=skip`.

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

### `deepseek`

DeepSeek’s OpenAI-compatible endpoint. Set [`DEEPSEEK_API_KEY`](environment.md#DEEPSEEK_API_KEY). See [the writer team](../learn/writer-team.md#writers-and-providers).

### `openai`

OpenAI’s Chat Completions API. Set [`OPENAI_API_KEY`](environment.md#OPENAI_API_KEY). See [the writer team](../learn/writer-team.md#writers-and-providers).

### `anthropic`

Anthropic’s Messages API. Set [`ANTHROPIC_API_KEY`](environment.md#ANTHROPIC_API_KEY). See [the writer team](../learn/writer-team.md#writers-and-providers).

### `mistral`

Mistral’s Chat Completions API. Set [`MISTRAL_API_KEY`](environment.md#MISTRAL_API_KEY). See [the writer team](../learn/writer-team.md#writers-and-providers).

### `opencode-console`

OpenCode’s pay-as-you-go API. Set [`OPENCODE_API_KEY`](environment.md#OPENCODE_API_KEY) and use an account with Console credits. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `ollama-local`

Ollama on port 11434. Use the model tag shown by `ollama list`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `lmstudio`

LM Studio on port 1234. Start its local API server and select a loaded model. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `llamacpp`

llama.cpp on port 8080. Start `llama-server` with the desired model. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `custom`

An OpenAI-compatible API at [`DESLOP_CUSTOM_BASE_URL`](environment.md#DESLOP_CUSTOM_BASE_URL). See [the writer team](../learn/writer-team.md#writers-and-providers).

### `claude`

Uses your Claude subscription through Claude Code. If prompted to sign in, run `claude auth login --claudeai`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `codex`

Uses your ChatGPT subscription through Codex CLI. If prompted to sign in, run `codex login` and choose **Sign in with ChatGPT**. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `cursor`

Cursor Agent. If prompted to sign in, run `agent login`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `kimi`

Kimi Code. If prompted to sign in, run `kimi login`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `antigravity`

Antigravity CLI. If prompted to sign in, run `agy` and follow the sign-in instructions. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `opencode`

OpenCode CLI. If prompted to sign in, run `opencode auth login` and connect the selected model’s provider. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `zcode`

ZCode CLI. If prompted to sign in, run `zcode login`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `omp`

Oh My Pi. If prompted to sign in, run `omp login` and choose the selected model’s provider. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `muse`

Muse Code. If prompted to sign in, run `muse login`. See [the writer team](../learn/writer-team.md#writers-and-providers).

### `vibe`

Mistral Vibe. If prompted to sign in, run `vibe --setup` and follow the sign-in instructions. See [the writer team](../learn/writer-team.md#writers-and-providers).
