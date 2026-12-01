# Reference projects

These five independent Git clones were moved here from `/Users/nicolas/Documents/github` at the user’s request. They are research references, not runtime dependencies or globally installed skills. Their source trees, Git metadata, licenses, and revisions were preserved. `manifest.json` records the original and new locations and full commit IDs.

| Directory | Upstream | Purpose |
| --- | --- | --- |
| humanizer | https://github.com/blader/humanizer | Contextual editing patterns and preservation guidance |
| avoid-ai-writing | https://github.com/conorbronsdon/avoid-ai-writing | Deterministic prose linting and editorial guidance |
| stop-slop | https://github.com/hardikpandya/stop-slop | Compact examples of formulaic writing |
| write-good | https://github.com/btford/write-good | General English prose linter |
| proselint | https://github.com/amperser/proselint | Conventional prose usage guidance |

Run the root project’s tests from its root; its pytest configuration restricts discovery to the root `tests/` directory. Exclude `reference-projects/` when doing source discovery for deslopify-me itself.
