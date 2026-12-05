# Quick start: the app

Paste a short text into the desktop app, watch the helpers work, and copy or save the result.

## Install

Install Git and [Rust with Cargo](https://www.rust-lang.org/tools/install). From a terminal, build and install Studio and its API.

```sh
git clone https://github.com/nicolas-found42/deslopify-me
cd deslopify-me
cargo install --locked --path . --bin deslop --bin deslop-api
```

Cargo normally installs the executables in `~/.cargo/bin`. Run `deslop` from your working directory to keep the new run folders there.

Sign in to [OpenRouter API keys](https://openrouter.ai/settings/keys) and create a key. OpenRouter lets you set a credit limit for a key. Keep the key private. In a zsh or bash terminal, run the next command. It waits for your key. Paste it and press Enter. The terminal hides the key as you paste it.

```sh
read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY
```

Use the same terminal for the next command. If you open another terminal later, set your key there too. See [environment variables](../reference/environment.md#OPENROUTER_API_KEY) for the key names.

## Open the app

Open the `deslop` executable. To open Studio with a UTF-8 text file already loaded, run `deslop --open draft.md`.

The **deslop studio** window opens and starts its local [editing API](../reference/api.md). The journey at the top shows five steps: **Your text**, **Your helpers**, **Watch it work**, **Final check** and **Your result**. In a narrow window, open the journey menu to see all five. Choose an information button (ⓘ) or a glossary term to read its definition. A short tour introduces the workspace on first launch. Press [**F1**](../reference/keys.md#app-tour) to take it again, or [**⌘K**](../reference/keys.md#app-cmd+k) to find any action by name. On Windows and Linux, Ctrl takes the place of ⌘.

![Step 1 with the draft, its spotted phrases and how it will be split into parts](../assets/app-text.png)

## Paste the text and start

Use a short sample that you can share. The app sends text to OpenRouter for the [judge](../learn/writers-and-judge.md#the-judge), which the app calls the checker, and to each provider that your helpers use. The [run folder](../reference/run-folder.md) on your computer stores the input, result, and run records.

Providers can charge for these requests. The app shows the cost it records. It keeps looking for a passing result until it passes or you stop it. See [app run limits](../learn/limits.md#app-runs-have-no-limits).

1. Paste your sample into **Your text**, or open or drop a file. For example, try “Our comprehensive plan will help the team deliver the report by Friday.” Highlights mark phrases the checks are likely to flag, and **How your text will be split** shows the [units](../learn/units.md) the app edits one at a time.
2. Choose **Next: choose your helpers**. Helpers are the app's name for [writers](../learn/writer-team.md). Choose **Add helpers** ([**⌘N**](../reference/keys.md#app-cmd+n)), select one or more models from providers you use, then confirm your selection.
3. Read **Ready to start?**. Fix anything it lists, then choose **Start** or press [**⌘↩**](../reference/keys.md#app-cmd+enter).

Studio uses the academic profile for every draft. It asks helpers to preserve qualifications, attribution, and technical terms.

![Your helpers showing two configured models, their pricing, the optional backup, and the Start and Test my helpers buttons](../assets/app-helpers.png)

## Watch it work

The helpers suggest edits to one part at a time. Each [try](../learn/tries.md), which the app calls an attempt, passes safety checks, then a meaning check, then scoring. **The attempt pipeline** shows how many attempts are at each station and how many were dropped. Select an attempt to compare it with the text it started from: underlines mark added words and a line through a word marks a cut.

Each [parameter](../learn/parameters.md), which the app calls a check, has a **floor**, the lowest score it accepts. The check board lists the score, pass line, and original score when available. Open a check to read what it measures. **Live story** tells what each attempt did. It appears beside the workspace or opens as a dialog in a narrow window. Choose **Improvements** or **Problems** to filter it.

![The Watch it work step with the attempt pipeline, highlighted edits and the check board](../assets/app-run.png)

When every part passes, **Final check** reads the whole text again, because two parts can pass alone and clash together.

## Take the result

Press [**⌘.**](../reference/keys.md#app-cmd+period) to let the current round finish and then stop. A round is one group of tries. **Stop now and keep the best version** stops at once.

**Your result** gives the outcome. **PASS** means the full text passed the final checks. **INCOMPLETE** means the run ended before the final checks could give a decision. Read [what a run returns](../learn/acceptance.md#what-a-run-returns) for each outcome. Compare before and after, and see which spotted phrases are gone.

Choose **Copy result** ([**⌘⇧C**](../reference/keys.md#app-cmd+shift+c)) or **Save as a file…** ([**⌘S**](../reference/keys.md#app-cmd+s)). The run folder keeps the result as [`best.txt`](../reference/run-folder.md#best.txt). **Edit this and run again** returns to step 1 with the result in the text box. **Start fresh** clears it.

## Build the helper team

Studio saves changes to your team as you make them. Use **Thinking** to set a helper's [reasoning effort](../learn/writer-team.md#reasoning-effort) when the model supports it. If the price is missing, choose **Enter price**. **Test my helpers** ([**⌘T**](../reference/keys.md#app-cmd+t)) sends a short request to each distinct helper using its current settings. This test is optional, and providers may charge for the requests. The **Backup helper** is the optional [fallback writer](../learn/search.md#escalation). See [the writer team](../learn/writer-team.md) and [prices](../learn/writer-team.md#prices).

Read [The stages of a try](../learn/tries.md) to follow what the judge checks.
