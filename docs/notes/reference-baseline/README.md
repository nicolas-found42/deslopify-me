# Frozen reference baseline

The comparison starts at revision `5313e8eaa1fbbabd1e2bd02edfe2de16129b2e1a`. The suite at that revision passed 195 tests with one ignored fixture-replay entry point. Both formatting checks, the docs checker, the 35-page docs build and the six debug binaries passed on macOS with Rust 1.99.0. The probe produced the same [observations](observations.json) from two independent target directories. Offline checks used synthetic text and paid calls were zero.

The probe records the general profile, the source audience, the engine writer team and settings, the requested Jev model, and separate bundled and effective manifest and rubric digests. The isolated binaries used the bundled policy, so the two identities match. The repository's top-level policy files point to the bundled source files. No saved user team or credentials were loaded for this baseline.

| Artifact | SHA-256 |
| --- | --- |
| `Cargo.lock` | `d6daae5ec1d2f8d0ca522a1ecf570d22afcf7bdb708667a57d08a18b96b2a71b` |
| Bundled battery source | `e30479902520356b41747f27bccb4ed942ed4eb69b410aa43046437ff6bb64fa` |
| Bundled proxy-floor source | `549478a6abcd6174e0f0786f10e8f95e8caba4123e450ba757a88ac578f3f2d2` |
| [System prompt received by the loopback writer](writer-edit-system.txt) | `ef240eae9b89f56084f5feb883ad3daa75562575398e6669cea6ca96fb03cf5d` |
| [Single-unit prompt received by the loopback writer](writer-edit-user.txt) | `6d3b19e109d700eeb4f78c0a9d85735892a177069db0daee6079fb9cf16ed020` |
| [Multi-unit prompt received by the loopback writer](mixed-markdown-edit-user.txt) | `2e5a543d4650fcce7c756d55d86c8120af8dcd688fe26613515eba5bded93565` |

The writer messages came from the original native CLI loopback scenarios `writer-edit` and `mixed-markdown-edit`. The server captures `requests.writer` in the integration test. Save each message's JSON-decoded `content` as UTF-8, with no added final newline. These fixtures used the loopback writer `parity/writer` and the requested judge `typesafe/jev-1.14-20261014`. The source label and expected answers remained in the test harness. [Original integration seam](../../../tests/native_cli.rs)

## Rebuild and replay

From the repository root, with the baseline files available in the current checkout:

```sh
set -e
repo=$(pwd)
scratch=$(mktemp -d)
baseline=5313e8eaa1fbbabd1e2bd02edfe2de16129b2e1a
git archive --output="$scratch/source.tar" "$baseline"
mkdir "$scratch/source"
tar -xf "$scratch/source.tar" -C "$scratch/source"
cp "$repo/docs/notes/reference-baseline/probe.rs" "$scratch/source/tests/reference_baseline.rs"
cd "$scratch/source"
for build in first second; do
  CARGO_TARGET_DIR="$scratch/$build" cargo test --locked --test reference_baseline -- --nocapture > "$scratch/$build.log"
  sed -n '/^BEGIN SNAPSHOT$/,/^END SNAPSHOT$/{ /^BEGIN SNAPSHOT$/d; /^END SNAPSHOT$/d; p; }' "$scratch/$build.log" > "$scratch/$build.json"
  cmp "$repo/docs/notes/reference-baseline/observations.json" "$scratch/$build.json"
done
CARGO_TARGET_DIR="$scratch/first" cargo test --locked --all-features
```

The legacy benchmark probe uses a dummy non-network credential. The unknown case finishes with an empty run and the zero-parallel case must be killed after a two-second deadline. The audit records the historical nonfinite metric artifacts and cost discrepancy. [Audit evidence](../external-resources.md)
