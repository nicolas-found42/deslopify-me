# Rust port verification

The original implementation at revision `baf381a` served as the behavioral reference. The Rust package provides all six installed commands and embeds the default battery. The repository's [native checks](../../.github/workflows/tests.yml) use synthetic cases and do not require live provider access.

## Reproduce the native checks

```sh
cargo test --locked --all-features
cargo build --locked --bins
cargo run --locked --manifest-path docs/site/Cargo.toml -- check
```

The command tests cover exit status, standard streams, and written files. Engine tests use controlled clocks and injected model adapters. The native receipt tests also capture outgoing requests using loopback providers. [Command tests](../../tests/native_cli.rs) · [Offline scenarios](../../tests/offline_commands.rs) · [Receipt tests](../../rust/native_receipt_integration.rs)

The byte-for-byte reference files are stored in one compressed JSON object keyed by run and filename. To inspect one from the repository root, run `gzip -dc rust/engine/fixtures/run-artifacts.json.gz | jq -jr '."winning-edit"."evaluation.json"'`.

## Historical comparison results

- The installed commands matched 120 offline cases on macOS ARM64 and 122 on Linux x86-64. Argument parsing matched 4,706 cases across nine modes. The tested cases covered at least help and diagnostics, offline preservation, saved-run reports, calibration planning, policy generation, and corpus floors. The Linux comparison included two cases that created non-UTF-8 filenames. [Command parser](../../rust/cli.rs)
- A differential probe compared 20 preservation fields across 2,370 synthetic inputs, including Unicode, Markdown, numbers, unit assembly, and semantic-audit questions. [Preservation](../../rust/preservation.rs) · [Text units](../../rust/units.rs)
- Sixteen end-to-end edit scenarios matched their expected exit status, output, best text, and final outcome. The request bodies matched for all 157 single-unit calls. All 17 multi-unit request bodies matched, with variable order observed for both implementations. With identical injected adapters and a controlled clock, a clean run and a winning edit produced 16 byte-identical files totaling 250,186 bytes. Fourteen search fixtures matched returned text, outcome, try records, scorer stage counts, and hashes of 64 writer prompts. [Engine](../../rust/engine.rs) · [Search](../../rust/engine/search.rs)
- The watcher matched four raw terminal checkpoints. Setup startup matched at 15 sizes from 17×9 to 150×48. Expanded setup checks matched 45 raw checkpoints on macOS and Linux x86-64. Linux ARM64 matched 43 against fresh captures, and the other two matched settled styled cells, cursor, and controls. A fixed-clock dashboard comparison matched all 59 frames. The result workflow matched saved files and settled styled cells. The picker verification saved and reopened 956 identical bytes through the unpriced-model workflow, and a separate writer-copy and fallback scenario matched 1,020 preference bytes. Some live modal and dashboard transitions still differed in their intermediate redraws. The terminal UI has since been replaced by the [desktop app](../../rust/desktop.rs). [Observer](../../rust/observe/)
- Eight benchmark scenarios passed expected outcomes. One nonempty run matched all 13 outgoing request bodies. Loopback framing and corpus-scoring comparisons matched 128 and 40 outgoing judge request bodies respectively. A historical saved calibration run produced byte-identical 2,748-byte annotations. [Benchmark](../../rust/bench.rs) · [Calibration](../../rust/calibration/) · [Corpus floors](../../rust/corpus_floors/)
- The native receipt verifier replayed five loopback runs with 85 captured request bodies. Four altered copies failed verification after changes to a unit score, final score, candidate hash, or judge request. The public calibration command excluded diagnostic evidence. An authorized production check passed the 31 mandatory floors on a short synthetic passage and wrote 12 typed requests. The release binary subsequently replayed its receipts offline to produce a pending annotation. An altered raw waiver answer was rejected. [Receipt verifier](../../rust/calibration/native.rs)
- Sixteen local HTTPS probes compared trust behavior with system roots, private PEM files, and hashed certificate directories. Other loopback cases exercised response compression, streaming, cancellation, connection reuse, and error handling. [Provider tests](../../rust/providers/tests.rs)

## Differences in live records

Two launches of the original implementation under the same conditions produced different elapsed times and terminal redraw streams. A file-dialog resize emitted 6,457 bytes in one original capture and 8,314 in another. A repeated one-unit edit produced the same text, exit status, and 11 ordered request bodies, while its event logs differed at the start timestamp.

Native run records identify the Rust judge transport and bind its typed receipts to the scores. Those fields change provenance bytes and hashes. Calibration keeps evidence from different scoring clients separate. [Run-folder reference](../reference/run-folder.md) · [Calibration evidence](calibration.md)
