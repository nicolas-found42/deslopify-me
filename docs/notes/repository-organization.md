# Reorganizing deslopify-me

The app ships as one Cargo package with six command entry points. The CLI and terminal app share the runner, engine, providers, and scoring policy. Cargo embeds the default battery in each binary. A run still writes its files in the working directory unless the caller specifies a path.

## What is in the checkout

| Area | Responsibility |
| --- | --- |
| [Cargo manifest](../../Cargo.toml) and [entry points](../../rust/bin/) | Define and dispatch the six commands listed in the [reference](../reference/tools.md). |
| [Runner](../../rust/runner.rs), [engine](../../rust/engine.rs), and [providers](../../rust/providers.rs) | Resolve settings and output paths, run the search, and call model providers. |
| [Terminal app](../../rust/ui.rs) and [observer](../../rust/observe.rs) | Render the setup and run screens, inspect saved events, and follow active runs. |
| [Battery](../../rust/battery.rs), [preservation](../../rust/preservation.rs), and [units](../../rust/units.rs) | Load and validate the mandatory policy, bind protected content to the source, and split text into passages. |
| [Benchmark](../../rust/bench.rs), [calibration](../../rust/calibration.rs), and [corpus floors](../../rust/corpus_floors.rs) | Evaluate writers, measure approval policy against human labels, and derive provisional corpus floors. |
| [Tests](../../tests/) and [CI](../../.github/workflows/tests.yml) | Keep native regression coverage and verify the package from a clean checkout. |
| [Documentation](../index.md) and [site generator](../site/) | Check examples, command references, and links, then build the static site. |

Run folders, corpus downloads, and generated site files are ignored. The [reference-project manifest](../../reference-projects/manifest.json) records independently maintained research checkouts. The app package builds without them.

## What comparable projects informed

Proselint bundles prose rules with its executable and uses paired examples to exercise rule behavior. LLM places several providers behind one command. Harlequin tests installed artifacts and terminal interactions in isolation. Those patterns informed the separation of immutable policy data, provider adapters, and offline checks. [Proselint](https://github.com/amperser/proselint) · [LLM](https://github.com/simonw/llm) · [Harlequin](https://github.com/tconbeer/harlequin)

## Migration in reviewable changes

The reorganization first identified the public entry points, output paths, and run artifacts that needed to survive a fresh installation. The native port replaced the runtime while retaining the run-folder format and the terminal workflow. [Run folder](../reference/run-folder.md) · [Port verification](rust-port.md)

## Developer checks

```sh
cargo fmt --all -- --check
cargo test --locked --all-features
cargo run --locked --manifest-path docs/site/Cargo.toml -- check
```

The install instructions and smoke-test command are in the [README](../../README.md#install-a-command-you-can-run-anywhere).
