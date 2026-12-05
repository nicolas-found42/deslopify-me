# Reorganizing deslopify-me

The Cargo package contains [Deslop Studio](../quick-start/app.md), the [editing API](../quick-start/api.md), and five [developer tools](../reference/tools.md). Studio uses the local editing API, whose runner calls the engine, providers, and scoring policy. The package embeds the default battery. A run writes its files in the working directory unless the caller specifies a path.

## What is in the checkout

| Area | Responsibility |
| --- | --- |
| [Cargo manifest](../../Cargo.toml) and [entry points](../../src/bin/) | Declare the package dependencies and dispatch the installed commands. |
| [Runner](../../rust/runner.rs), [engine](../../rust/engine.rs), and [providers](../../rust/providers.rs) | Resolve settings and output paths, run the search, and call model providers. |
| [Desktop app](../../rust/desktop.rs) and [observer](../../rust/observe.rs) | Show the setup and run steps, inspect saved events, and follow active runs. |
| [Battery](../../rust/battery.rs), [preservation](../../rust/preservation.rs), and [units](../../rust/units.rs) | Load and validate the mandatory policy, bind protected content to the source, and split text into passages. |
| [Benchmark](../../rust/bench.rs), [calibration](../../rust/calibration.rs), and [corpus floors](../../rust/corpus_floors.rs) | Evaluate writers, measure approval policy against human labels, and derive provisional corpus floors. |
| [Tests](../../tests/) and [CI](../../.github/workflows/tests.yml) | Keep native regression coverage and verify the package from a clean checkout. |
| [Documentation](../index.md) and [site generator](../site/) | Check examples, command references, and links, then build the static site. |

Run folders, corpus downloads, and generated site files are ignored. The [reference-project manifest](../../reference-projects/manifest.json) records independently maintained research checkouts. The app package builds without them.

## What comparable projects informed

Proselint bundles prose rules with its executable and uses paired examples to exercise rule behavior. LLM places several providers behind one command. Harlequin tests installed artifacts and terminal interactions in isolation. Those patterns informed the separation of immutable policy data, provider adapters, and offline checks. [Proselint](https://github.com/amperser/proselint) · [LLM](https://github.com/simonw/llm) · [Harlequin](https://github.com/tconbeer/harlequin)

## Migration in reviewable changes

The reorganization first identified the public entry points, output paths, and run artifacts that needed to survive a fresh installation. The native port replaced the runtime while retaining the run-folder format and the terminal workflow. [Run folder](../reference/run-folder.md) · [Port verification](rust-port.md)

## Meaning audit re-checks

The editor can fetch another judge reply. Calibration has to decide whether the replies in a saved run justify its result. These paths once disagreed about which passage checks a waiver exempts. They now use the same module to select near-floor failures, request a tiebreak for split readings, and merge the answers. The first reply determines the waiver for the entire audit. [Earlier waiver fix](https://github.com/nicolas-found42/deslopify-me/commit/5ae82e24bf71e352864f991bd2f766456fd43674) · [Re-check policy](../../rust/engine/recheck.rs)

The editor owns provider calls and event order. Replay checks each saved reply against the original question and rejects missing or surplus replies. Both paths have tests for a split reading. Replay also checks that a settled question keeps its value while another question goes to a tiebreak. [Editor tests](../../rust/engine/tests.rs) · [Replay tests](../../rust/calibration/native/tests.rs)

The editor and calibration replay also use the same typed meaning-audit requests. The manifest lists answer IDs in definition order. The judge receives questions grouped by the text each one evaluates, including a separate request for each citation. Replay compares both the question and that text with the saved request. [Judge adapter](../../rust/providers/scorer.rs) · [Receipt replay](../../rust/calibration/native.rs)

## Style score re-checks

The editor and calibration replay use the same rules to choose which style scores to repeat. During search, all failing scores must be uncertain before the editor requests another reading. A passing unit repeats uncertain scores. Final document verification also repeats a score that passed on the unit and failed on the document. Each parameter settles separately, so one parameter can need a third reading after another has settled on two. [Re-check policy](../../rust/engine/recheck.rs) · [Editor tests](../../rust/engine/tests.rs)

The editor chooses the shuffle seeds and records readings in request order. Replay compares recorded readings against the typed replies, including the number of readings used for each parameter. [Final verification](../../rust/engine/search/terminal.rs) · [Receipt replay tests](../../rust/calibration/native/tests.rs)

## Command output

The output module chooses the encoding, buffering and exit behavior for each kind of command output. An observer text report writes directly. When its reader closes the pipe, the observer exits 1 silently. A small JSON report redirected to the same pipe fails on the final flush, emits a diagnostic, and exits 120. Process tests exercise both paths, help output and the offline preservation check. [Output delivery](../../rust/output.rs) · [Command tests](../../tests/offline_commands.rs)

## Search rounds and protected Markdown

The search loop decides whether to continue, wait for writers, or verify the document. The round planner chooses the parent entries for each passage. During seed rounds each try borrows the original entry. Later tries borrow entries from the current archive. Once the tries finish, the planner groups scored candidates by passage. Selection sorts each group by objective and original slot number before updating the archive. The recorded scenarios exercise multi-passage selection, recombination, cancellation, and resource limits. [Round planning and selection](../../rust/engine/search/round.rs) · [Search fixtures](../../rust/engine/search_parity.rs) · [Cancellation tests](../../rust/engine/tests.rs)

`ProtectedText` ties a text's byte ranges to its Unicode character index. Unit splitting, prose diagnostics, and preservation checks can use the same detected spans for several views of that text. Each view keeps its own rules. For example, the formatting view retains headings, while the prose view masks them. Sentence and unit offsets still count characters in the original text. [Protected Markdown](../../rust/preservation/protected.rs) · [Unit splitting](../../rust/units.rs) · [Diagnostic findings](../../rust/spec.rs)

The December architecture review compared 144 synthetic inputs before and after these changes. The comparisons covered detected spans, editable and semantic views, sentences, units, source facts, preservation reports, and diagnostic findings. All outputs matched byte for byte. The search fixtures separately compare returned text, prompt hashes, and saved run files. [Search fixture checks](../../rust/engine/search_parity.rs) · [Saved-file comparisons](../../rust/engine/artifact_parity.rs)

The benchmark counts repeated writers by their resolved provider and model. The observer reads versioned logs and uses writer-availability events to diagnose a stopped run. The corpus floor study checks the provenance recorded when each sample was scored before reusing that score. [Benchmark settings](../../rust/bench.rs) · [Observer verdict](../../rust/observe/summary.rs) · [Saved corpus scores](../../rust/corpus_floors.rs)

## Developer checks

```sh
cargo fmt --all -- --check
cargo test --locked --all-features
cargo run --locked --manifest-path docs/site/Cargo.toml -- check
```

The [README](../../README.md#install-studio-and-the-api) shows how to install Studio and the API. The [Jev development review](jev-development-review.md) describes the optional cookbook and evidence checks.
