# Quick start: the app

Paste a short text into the terminal app. Follow the changes and copy or save the result.

## Install

Install Git and [Rust with Cargo](https://www.rust-lang.org/tools/install). From a terminal, build and install the six native commands.

```sh
git clone https://github.com/nicolas-found42/deslopify-me
cd deslopify-me
cargo install --locked --path .
deslop --help
```

Cargo normally installs the executables in `~/.cargo/bin`. Run `deslop` from your working directory to keep the new run folders there.

Sign in to [OpenRouter API keys](https://openrouter.ai/settings/keys) and create a key. OpenRouter lets you set a credit limit for a key. Keep the key private. In a zsh or bash terminal, run the next command. It waits for your key. Paste it and press Enter. The terminal hides the key as you paste it.

```sh
read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY
```

Use the same terminal for the next command. If you open another terminal later, set your key there too. See [environment variables](../reference/environment.md#OPENROUTER_API_KEY) for the key names.

## Open the app

```sh
deslop
```

Setup opens in color, even when your shell sets `NO_COLOR`. For grayscale, launch with `TEXTUAL_COLOR_SYSTEM=monochrome deslop`. Press [**F1**](../reference/keys.md#app-help) for help. Press [**F8**](../reference/keys.md#setup-writing-desk) to write with the team controls out of view. Press [**F2**](../reference/keys.md#app-actions) to find an action by name.

![The setup screen with the draft editor, Create writer team, and Start run](../assets/tui-setup.svg)

## Paste the text and start

Use a short sample that you can share. The app sends text to OpenRouter for the [judge](../learn/writers-and-judge.md#the-judge) and to each provider that your writers use. The [run folder](../reference/run-folder.md) on your computer stores the input, result, and run records.

Providers can charge for these requests. The run screen shows the cost that the app records. The app keeps looking for a passing result until it passes or you stop it. See [app run limits](../learn/limits.md#app-runs-have-no-limits).

1. Open **Create writer team** and choose **Add writer** (Ctrl+N). Pick one or more models from providers you use.
2. Paste your sample. For example, try “Our comprehensive plan will help the team deliver the report by Friday.”
3. Choose **Start run** or press [**Ctrl+R**](../reference/keys.md#setup-ctrl+r). If Setup lists a problem, fix it and press Ctrl+R to run the draft already in the editor.

The writers suggest edits to your text. The judge checks whether the edits keep the meaning and scores the ones that pass the meaning check. Each [parameter](../learn/parameters.md) has a **floor**, the lowest score it accepts.

Press [**t**](../reference/keys.md#run-read) to read the best text. Press [**v**](../reference/keys.md#run-view) to change the text view. In a comparison, underlines mark added words and a line through a word marks a cut.

Press [**g**](../reference/keys.md#run-sections) to see the sections and keys. Open **Parameters** to see which scores need to improve. Open **Writers at work** to see a [try](../learn/tries.md), which is one writer's attempt to edit part of your text. Press [**Esc**](../reference/keys.md#run-overview) to go back to the overview while the run continues.

![The run overview with the draft on the left and parameter checks and writer activity on the right](../assets/tui-run.svg)

## Take the result

Press [**s**](../reference/keys.md#run-stop) to let the current round finish and then stop. A round is one group of tries. Press [**x**](../reference/keys.md#run-stop-now) to stop at once.

Read the outcome in **Run result**. If you stay in a section after the run ends, press [**t**](../reference/keys.md#run-read) to open the result. **PASS** means the full text passed the final checks. **INCOMPLETE** means the run ended before the final checks could give a decision. Read [what a run returns](../learn/acceptance.md#what-a-run-returns) for each outcome.

Press [**c**](../reference/keys.md#run-copy) to copy the result or [**w**](../reference/keys.md#run-save) to save it. The run folder keeps the saved result as [`best.txt`](../reference/run-folder.md#best.txt). Press [**b**](../reference/keys.md#run-back) to return to Setup, or [**u**](../reference/keys.md#run-reuse) to return with the result in the text box.

## Build the writer team

Open **Writer team** in Setup to choose other writers. Use **Add writer** to choose a model from a [provider](../reference/providers.md) where you have a key. Select the writer and press **e** to choose its reasoning effort, or leave it at **Default**. If the price is missing, press **p** to enter it. **Test team** sends each distinct writer a short request using its current settings. See [the writer team](../learn/writer-team.md) and [prices](../learn/writer-team.md#prices).

Read [The stages of a try](../learn/tries.md) to follow what the judge checks.
