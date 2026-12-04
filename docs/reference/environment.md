# Environment variables

Launch deslopify-me from zsh to use direct API keys already exported by `~/.zshenv`. CLI writers use their own sign-in or credential configuration. [The writer team](../learn/writer-team.md#writers-and-providers) explains providers.

## Keys

### `OPENROUTER_API_KEY`

Required. The judge runs on OpenRouter, and so do OpenRouter writers. See [the judge](../learn/writers-and-judge.md#the-judge).

### `GROQ_API_KEY`

The key for [`groq`](providers.md#groq) writers. See [the writer team](../learn/writer-team.md).

### `ZAI_API_KEY`

The key for [`zai-coding`](providers.md#zai-coding) writers. See [the writer team](../learn/writer-team.md).

### `OLLAMA_CLOUD_API_KEY`

The key for [`ollama`](providers.md#ollama) writers. See [the writer team](../learn/writer-team.md).

### `OLLAMA_API_KEY`

Read for [`ollama`](providers.md#ollama) when `OLLAMA_CLOUD_API_KEY` is not set. See [the writer team](../learn/writer-team.md).

### `OPENCODE_API_KEY`

The key for [`opencode-go`](providers.md#opencode-go) writers. See [the writer team](../learn/writer-team.md).

## The app

### `TEXTUAL_ANIMATIONS`

`none` turns off animated transitions, fading and caret blinking. See [the search](../learn/search.md#the-best-text-and-the-archive).

### `DESLOP_REDUCED_MOTION`

Set to `1`, `true`, or `yes` to use settled frames immediately and keep the caret steady while you follow [the search](../learn/search.md).

### `XDG_CONFIG_HOME`

Where the [`settings.json`](run-folder.md#settings.json) folder lives. Default: `~/.config`. See [the writer team](../learn/writer-team.md).
