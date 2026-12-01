# deslopify-me

Edit formulaic prose while preserving what it says. Writer models propose edits; TypeSafe Jev supplies typed judgments; code decides which candidates can replace the source.

For academic papers, use `--profile academic`. It protects quotations, citations, references, tables, and numeric occurrences, then requires independent meaning checks before accepting a rewrite. It does not verify the truth of the original paper or determine its authorship.

## Run

Requires Python 3.11+, `uv`, and an `OPENROUTER_API_KEY` in the environment. Never put a key in a document or command argument.

```sh
uv sync --locked
uv run deslop.py paper.md --profile academic -o edited.md --budget 0.10
uv run deslop.py paper.md --profile academic --tui
```

The TypeSafe SDK points to OpenRouter and defaults to the tested `typesafe/jev-1.14` model. `--jev-model` remains available for explicitly choosing another compatible model. The writer defaults remain DeepSeek V4 Flash and Mistral Nemo with provider price filters. Availability can change; `--writers mistralai/mistral-nemo` selects one writer explicitly.

Input writing leaves the computer for the configured judge and writer providers. Run reports and request logs also contain the writing. The program does not automatically redact names in user inputs.

For a check that makes no API calls and does not need credentials:

```sh
uv run deslop.py edited.md --profile academic --check-against paper.md
```

This prints JSON and exits 1 if deterministic preservation checks fail, 0 if they pass, and 2 for input errors. A passing offline check explicitly reports whether semantic review is still needed; it cannot prove factual equivalence.

## Academic editing

- Keep quotations, citation strings, reference entries, headings, pipe-table contents, links, footnotes, and code exact, including occurrence counts and order.
- Freeze identified reference sections and standalone protected blocks. Keep them outside style scoring and copy them directly into the result.
- Preserve editable numeric occurrences in order, including repeated values, signs, currency, percentages, decimals, and exponents. Reject missing detected names and new detected names.
- Ask separate typed questions about each original sentence, each revised sentence, and each citation occurrence. Check omitted assertions, unsupported additions, changed relationships or qualifications, and citation reassignment.
- Accept a candidate only when every required meaning judgment reaches 0.85. Uncertain, missing, invalid, and failed judgments do not become approval; the source remains available.
- Keep sentence-length, punctuation, conjunction, and hedge scores advisory. Necessary uncertainty and technical terms may stay.
- Preserve unit separators and check the assembled document before returning it.

The exact recognizer covers common Markdown and citation forms. It is not a complete Markdown, APA, or document-format parser. Numerical string checks do not bind every number to its entity, measure, unit, or time period; the semantic checks address those relationships but are fallible. Review consequential academic edits. See [academic-safety.md](docs/academic-safety.md) for the policy and its limits.

`--profile general` is the default for compatibility. It retains stricter style scoring while using the same exact-span and numeric safeguards. The additional sentence and citation meaning audit is mandatory in academic mode.

## Results and stopping

A normal CLI run writes under `runs/<timestamp>/`:

- `input.txt`: the original input.
- `best.txt` and `report.md`: the best checked candidate and run outcome when scoring occurred.
- `history.json` and `events.jsonl`: scores, candidates, rejected attempts, and semantic audit judgments.
- `requests/`: credential-free TypeSafe request and response payloads.

Exit 0 means the style completion criterion was met; 1 means a stopped or failed run. A stopped run can still write its best checked candidate, so read the outcome. A runtime error does not overwrite the requested output. Unknown or invalid provider costs stop editing rather than silently counting as zero.

`--budget` is a stopping target, not a provider-enforced cap. The loop checks accumulated cost between rounds, so current and concurrent requests can overshoot it. `--max-iters`, `--k`, and a smaller number of writers bound experimentation further. Zero budget retains the historical meaning of no limit.

Other options include `--allow`, `--threshold`, `--tolerance`, `--patience`, `--polish`, `--unit-words`, and `--system-file`. A custom system prompt still receives the academic preservation instructions when that profile is selected. Style tolerance never waives the semantic admission checks.

## Tests and evidence

```sh
uv run --locked pytest -q
```

The current suite runs offline and restricts discovery to root `tests/`. It covers exact material, repeated and signed numbers, reference boundaries, citation occurrences, whitespace, source fallback, semantic uncertainty/errors, and CLI output preservation. Fake ports exercise the real engine acceptance path.

With an approved API budget, run the opt-in synthetic Jev probes explicitly:

```sh
uv run --locked python tests/live_academic.py runs/academic-probe
```

The live probes include ordinary paraphrases, technical-word uncertainty, unit changes, dropped claims, stronger certainty, and reassigned citations. They retain raw inputs and answers. Do not adjust thresholds simply to make these examples pass.

The original snapshot advertised 179 tests and historical lab/benchmark results, but those test and result directories were absent. Those claims are preserved as historical context in [historical-benchmarks.md](docs/historical-benchmarks.md); they are not presented as current verified results. New regression tests and live synthetic probes do not establish performance on every academic paper or replace independent human evaluation.

## Reference projects

The five research clones now live under [reference-projects/](reference-projects/README.md): Humanizer, Avoid AI Writing, Stop Slop, write-good, and proselint. Their revisions and move receipts are in `reference-projects/manifest.json`. They remain independent clones, are excluded from the parent’s future Git staging by `.gitignore`, and are not application dependencies.

## Files

`deslop.py` handles the CLI. `engine.py` owns the editing loop, scorer, writers, and reports. `preservation.py` owns protected spans, academic instructions, semantic question wording, and decision thresholds. `spec.py` handles deterministic style and preservation checks. `units.py` splits and rejoins documents without losing separators. `tui.py` displays the same profile policy as the optimizer. The original corpus and laboratory scripts remain available for further evaluation.
