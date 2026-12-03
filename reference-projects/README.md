# Reference projects

These five independent Git clones were used as research references. Their upstream locations and reviewed revisions are recorded in [the manifest](manifest.json). The Rust package builds without them.

| Directory | Upstream | Purpose |
| --- | --- | --- |
| humanizer | https://github.com/blader/humanizer | Contextual editing patterns and preservation guidance |
| avoid-ai-writing | https://github.com/conorbronsdon/avoid-ai-writing | Deterministic prose linting and editorial guidance |
| stop-slop | https://github.com/hardikpandya/stop-slop | Compact examples of formulaic writing |
| write-good | https://github.com/btford/write-good | General English prose linter |
| proselint | https://github.com/amperser/proselint | Conventional prose usage guidance |

Run the app’s tests with `cargo test --locked --all-features` from the repository root.
