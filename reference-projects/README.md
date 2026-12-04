# Reference projects

These independent Git clones are local research references. The tracked [manifest](manifest.json) records their upstream locations and pinned revisions. The Rust package builds without them.

| Directory | Upstream | Purpose |
| --- | --- | --- |
| humanizer | https://github.com/blader/humanizer | Contextual editing patterns and preservation guidance |
| avoid-ai-writing | https://github.com/conorbronsdon/avoid-ai-writing | Deterministic prose linting and editorial guidance |
| stop-slop | https://github.com/hardikpandya/stop-slop | Compact examples of formulaic writing |
| write-good | https://github.com/btford/write-good | General English prose linter |
| proselint | https://github.com/amperser/proselint | Conventional prose usage guidance |
| ai-slop-detector | https://github.com/FeedHive/ai-slop-detector | Before-and-after examples in `patterns.json` for style checks and writer prompts |
| anbeeld-writing | https://github.com/Anbeeld/WRITING.md | Genre-specific editing guidance and a checklist for preserving uncertainty, attribution, and scope in `WRITING.md` |
| editeval | https://github.com/facebookresearch/EditEval | Archived benchmark with separate clarity, coherence, and other editing tasks. Datasets are fetched separately |
| harper | https://github.com/Automattic/harper | Offline Rust grammar checker for baseline comparisons and span-based suggestions |
| shuorenhua | https://github.com/MrGeDiao/shuorenhua | Chinese-first rewrite skill with fidelity and over-editing gates in `evals/v2.5/criteria.md` |
| snifftest | https://github.com/DanRWilloughby/snifftest | Deterministic and judge-based checks with explicit near-misses in `rules/default.yaml` and seeded defects in `bench/` |
| unslop | https://github.com/OPSHARP/unslop | Benchmark that measures detection, repair, collateral damage, and exact preservation of clean prose separately. The published product result missed its release bar |
| vale | https://github.com/vale-cli/vale | Markup-aware prose linting with configurable scopes and format-specific fixtures in `testdata/` |
| vale-ai-tells | https://github.com/tbhb/vale-ai-tells | Technical-documentation rules and a false-positive fixture in `test-false-positives.md` |

## Curated lists

- Compare recurring style rules and look for deterministic implementations. [Awesome AI Slop Removal](https://github.com/ravsau/awesome-ai-slop-removal)
- Find candidate writers and check the list's published rewrite comparisons and examples. [Awesome Humanizer Skills](https://github.com/zhuyansen/awesome-humanizer-skills)
- Find editing references for specific formats, including email, newsletters, and articles. [Awesome Anti-Slop](https://github.com/s04/awesome-anti-slop)
- Explore language-specific rule packs and papers on recurring vocabulary. [Awesome Slop](https://github.com/hwajongpark/awesome-slop)
- Compare prose rules, filters, and document plugins across two linter ecosystems. [Vale Package Explorer](https://vale.sh/explorer/), [textlint rule collection](https://github.com/textlint/textlint/wiki/Collection-of-textlint-rule)
- Find smaller writing skills through the maintenance survey and reuse its search vocabulary. [AI Writing Skill Field Guide](https://github.com/Daguilar0123/ai-writing-skill-field-guide)

Run the app’s tests with `cargo test --locked --all-features` from the repository root.
