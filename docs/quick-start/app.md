# Quick start: the app

Paste a short text into the terminal app. Follow the changes and copy or save the result.

## Install

Install Git and [uv](https://docs.astral.sh/uv/getting-started/installation/). The app uses Python 3.11 or later. uv can install a compatible version when you set up the project.

```sh
git clone https://github.com/nicolas-found42/deslopify-me
cd deslopify-me
uv sync --locked
```

To run the app outside this checkout on macOS or Linux, install it into a new directory and add its commands to your shell path.

```sh
uv run --locked python tools/install.py "$HOME/.local/share/deslopify-me"
export PATH="$HOME/.local/share/deslopify-me/bin:$PATH"
deslop --help
```

Use `deslop` in place of `uv run deslop.py` with this installation. New run folders go under the current working directory.

Sign in to [OpenRouter API keys](https://openrouter.ai/settings/keys) and create a key. OpenRouter lets you set a credit limit for a key. Keep the key private. In a zsh or bash terminal, run the next command. It waits for your key. Paste it and press Enter. The terminal hides the key as you paste it.

```sh
read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY
```

Use the same terminal for the next command. If you open another terminal later, set your key there too. See [environment variables](../reference/environment.md#OPENROUTER_API_KEY) for the key names.

## Open the app

```sh
uv run deslop.py --here
```

[`--here`](../reference/cli.md#--here) opens Setup in the same terminal. On macOS, the app can open in a new Ghostty window when you leave out this option. Choose **How to use the app** or press [**F1**](../reference/keys.md#app-help) for help.

![Setup with the text box, Start run button, and optional writer team and run settings](../assets/tui-setup.svg)

## Paste the text and start

Use a short sample that you can share. The app sends text to OpenRouter for the [judge](../learn/writers-and-judge.md#the-judge) and to each provider that your writers use. The [run folder](../reference/run-folder.md) on your computer stores the input, result, and run records.

Providers can charge for these requests. The run screen shows the cost that the app records. The app keeps looking for a passing result until it passes or you stop it. See [app run limits](../learn/limits.md#app-runs-have-no-limits).

1. Paste your sample into the text box. For example, try “Our comprehensive plan will help the team deliver the report by Friday.”
2. Keep the two default OpenRouter writers for your first run. You can find them under **Writer team**.
3. Choose **Start run** or press [**Ctrl+R**](../reference/keys.md#setup-ctrl+r). If Setup lists a problem, fix it and try again.

The writers suggest edits to your text. The judge checks whether the edits keep the meaning and scores the ones that pass the meaning check. Each [parameter](../learn/parameters.md) has a **floor**, the lowest score it accepts.

Press [**t**](../reference/keys.md#run-read) to read the best text. Press [**v**](../reference/keys.md#run-view) to change the text view. In a comparison, underlines mark added words and a line through a word marks a cut.

Press [**g**](../reference/keys.md#run-sections) to see the sections and keys. Open **Parameters** to see which scores need to improve. Open **Writers at work** to see a [try](../learn/tries.md), which is one writer's attempt to edit part of your text. Press [**Esc**](../reference/keys.md#run-overview) to go back to the overview while the run continues.

![The run screen during round 4](../assets/tui-run.svg)

## Take the result

Press [**s**](../reference/keys.md#run-stop) to let the current round finish and then stop. A round is one group of tries. Press [**x**](../reference/keys.md#run-stop-now) to stop at once.

Read the outcome in **Run result**. If you stay in a section after the run ends, press [**t**](../reference/keys.md#run-read) to open the result. **PASS** means the full text passed the final checks. **INCOMPLETE** means the run ended before the final checks could give a decision. Read [what a run returns](../learn/acceptance.md#what-a-run-returns) for each outcome.

Press [**c**](../reference/keys.md#run-copy) to copy the result or [**w**](../reference/keys.md#run-save) to save it. The run folder keeps the saved result as [`best.txt`](../reference/run-folder.md#best.txt). Press [**b**](../reference/keys.md#run-back) to return to Setup, or [**u**](../reference/keys.md#run-reuse) to return with the result in the text box.

## Build the writer team

Open **Writer team** in Setup to choose other writers. Use **Add writer** to choose a model from a [provider](../reference/providers.md) where you have a key. If the price is missing, select the writer and use **Set price**. **Test team** sends each writer one short request. See [the writer team](../learn/writer-team.md) and [prices](../learn/writer-team.md#prices).

Open **Run settings** to change who the text is for, which terms can stay, or how the app searches. The default settings work for the first run.

Read [The stages of a try](../learn/tries.md) to follow what the judge checks.
