# deslopify-me

deslopify-me edits text that sounds formulaic. Writers suggest edits. The judge, TypeSafe Jev, checks whether the edits keep the same meaning and measures patterns in the writing.

A parameter is one question about the text. A floor is the lowest score that a parameter accepts. To pass, the result must reach all 31 floors, pass the meaning checks in both directions, and pass the checks on the full document.

**Documentation: [nicolas-found42.github.io/deslopify-me](https://nicolas-found42.github.io/deslopify-me/)**

![The app's Watch it work step shows the attempt pipeline, each part and the check board](docs/assets/app-run.png)

## Start

Run `deslop` to open the desktop app. Paste your text, choose **Add a helper** to pick a writer model, then choose **Start**. The app remembers your team for the next draft. The app sends text to OpenRouter for the judge and to the providers for your writers. It also saves the input in a run folder on your computer. Providers can charge for a run. The app shows the cost it records. Press **⌘.** (Ctrl+. on Windows and Linux) to stop after the current round.

Use Tab and Shift+Tab to move between controls. Open **Find an action** with ⌘K (Ctrl+K on Windows and Linux). The journey becomes a menu in narrow windows, with **Live story** and the glossary below the current step. See the [keyboard reference](docs/reference/keys.md).

- [Quick start for the app](docs/quick-start/app.md) shows how to install it, set your OpenRouter key, and run your first text.
- [Quick start for the command line](docs/quick-start/cli.md) shows how to edit a file with your saved writer team.
- [Learn](docs/learn/why.md) teaches the concepts in order: writers and the judge, parameters and floors, units, tries, the search, acceptance.
- [Guides](docs/guides/academic-paper.md) each do one task, such as [checking an edit offline](docs/guides/check-an-edit-offline.md) or [finding out why a run did not pass](docs/guides/why-a-run-did-not-pass.md).
- [Reference](docs/reference/cli.md) covers every option, key, parameter, outcome, event, provider and file.

Read [Calibration](docs/learn/calibration.md) to see how the project tests the floors. For claims about the content itself, check the source facts separately.

## Install a command you can run anywhere

Install Rust and Cargo, then run the following command from this checkout. Cargo builds six native executables. They embed the default policy, run in the directory where you launch them, and need no separate runtime.

```sh
cargo install --locked --path .
deslop --help
```

To start the desktop app from this checkout, run `cargo run --locked --bin deslop`.

| Command | Purpose |
|---|---|
| `deslop` | Edit a file or standard input, open the desktop app, or check an edit offline |
| `deslop-observe` | Watch an active run or inspect a saved one |
| `deslop-bench` | Benchmark writers on a corpus |
| `deslop-calibrate` | Prepare evidence, plan a calibration study, and report results |
| `deslop-make-battery` | Build the scoring battery and apply calibrated floors |
| `deslop-corpus-floors` | Score an external corpus and derive proxy floors |

## Develop

```sh
cargo fmt --all -- --check
cargo test --locked --all-features
cargo build --locked --bins
```

The command entry points are in [src/bin](src/bin). The [editing engine](rust/engine.rs), [desktop app](rust/desktop.rs), and [providers](rust/providers.rs) share the [scoring policy](rust/battery.rs) and [preservation checks](rust/preservation.rs).

The [documentation](docs/index.md) includes examples for the six commands. Build and check the documentation site locally with the following commands.

```sh
cargo run --locked --manifest-path docs/site/Cargo.toml -- check
cargo run --locked --manifest-path docs/site/Cargo.toml -- build --out _site
```
