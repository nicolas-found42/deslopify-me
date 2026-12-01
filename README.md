# deslopify-me

Edit formulaic prose while preserving what it says. Writer models propose edits; TypeSafe Jev supplies typed judgments; code decides which candidates can replace the source.

For academic papers, use `--profile academic`. It protects quotations, citations, references, tables, and numeric occurrences, then requires independent meaning checks before accepting a rewrite. It does not verify the truth of the original paper or determine its authorship.

## Run

Requires Python 3.11+, `uv`, and an `OPENROUTER_API_KEY` in the environment (the Jev judge runs on OpenRouter). Never put a key in a document or command argument. Keys are read from the environment only; run under zsh so `~/.zshenv` exports them.

```sh
uv sync --locked
uv run deslop.py                                   # the app: build a model team, paste the text, run
uv run deslop.py paper.md --profile academic -o edited.md --budget 0.10
uv run deslop.py paper.md --profile academic --tui # the app, running this file at once
```

### The app

`uv run deslop.py` with no input (or any `--tui` run) opens the app in a new Ghostty window, in your current directory, under zsh. `--here` keeps it in the current terminal; `DESLOP_NO_GHOSTTY=1` turns the Ghostty launch off. Without Ghostty installed it falls back to the current terminal. `watch.command` does the same for the clipboard text and copies the result back (`--copy`).

- **Team** (left): `a`/ctrl+n adds a writer, `p` sets a price, `d` removes, `t`/ctrl+t sends each writer one tiny request and shows which work (and why not). The picker lists each provider's live models with context and $/M prices, filters as you type, sorts by clicking a column, and adds several at once (space marks, enter adds). Any model can be added again, even one already on the team: each row is a writer, so A twice and B once means A makes 2 of every 3 tries. `d` removes the selected row. The CLI does the same with a repeated writer: `--writers a,a,b`.
- **Text** (right): type, paste (your terminal's paste works), load a file (ctrl+o), or paste the clipboard. **Options**: profile, judge model, budget, tries per round, words that may stay, and more under “More options”.
- **Start** with ctrl+r. The run screen is the live dashboard: `s` or `q` stops after the round (press again, or `x`, to stop now), digits switch units, then `c` copies the result, `w` saves it, `u` uses it as the next input, `b` goes back. The result is also in `runs/<timestamp>/best.txt` and is delivered to `-o`/`--copy` the moment the run ends, so closing the window afterwards loses nothing.
- The last team and options are remembered in `~/.config/deslopify-me/settings.json`: model names, prices and numbers only, never a key or a text.

### Providers

A writer is `provider:model`; a bare id is an OpenRouter model, so `--writers deepseek/deepseek-v4-flash` still works.

| provider | key variable | writers billed by |
|---|---|---|
| `openrouter` | `OPENROUTER_API_KEY` | the cost OpenRouter reports with each call |
| `groq` | `GROQ_API_KEY` | tokens × the price Groq lists |
| `zai` | `ZAI_API_KEY` | tokens × Z.ai's published price (pay-as-you-go; needs a balance) |
| `zai-coding` | `ZAI_API_KEY` | your Coding Plan (flat). Z.ai licenses that plan for coding tools; check its terms before using it for other work |
| `ollama` | `OLLAMA_CLOUD_API_KEY` | your plan (flat) |
| `meta` | `META_MUSE_API_KEY` | tokens × Meta's published price |

```sh
uv run deslop.py draft.txt --writers groq:openai/gpt-oss-20b,ollama:deepseek-v4.1-flash,mistralai/mistral-nemo --budget 0.10
```

The budget counts what it can measure. A model with no known per-token price (`--price groq:some-model=0.10,0.50`, or `=free`) is refused until you give one; `=skip` leaves its spend out of the budget on purpose, and the screen and report mark it “not counted” instead of $0.00. Flat plans show as “plan”. Prices for Z.ai and Meta live in `providers.py` (`PRICES`, with the date they were checked); Groq and OpenRouter prices come from their own listings.

A writer whose account cannot serve it (a bad key, an empty balance, a plan without that model, HTTP 401/402/403/404, Z.ai's balance and plan errors) is skipped at once with the provider's own message in the log and the report, and the run continues on the others. Rate limits and network errors only delay a round. Providers other than OpenRouter get reasoning switched off where they have a switch for it, and drop a request field they reject (once, remembered for the run). OpenRouter requests are never altered, because their price cap rides in the same field.

The TypeSafe SDK points to OpenRouter and defaults to the tested `typesafe/jev-1.14` model. `--jev-model` (or the judge menu in the app) chooses another compatible model. The writer defaults remain DeepSeek V4 Flash and Mistral Nemo with provider price filters. Availability can change.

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

A run ends at the first of these. Every one is optional except the style criterion, and each works the same in the app (under “Stop the run when…”) and on the command line:

| ends the run | app | CLI | outcome |
|---|---|---|---|
| every unit passes its style criterion in two scorings, or stops improving | always on | `--tolerance`, `--patience`, `--polish` | success, or stopped |
| the **grade** reaches a target | `grade ≥` | `--target-grade 0.85` | success |
| a **time limit** passes (a round in progress is cut) | `minutes` | `--time-limit 90s` / `5m` / `1h` | stopped |
| a **round limit** | `rounds` | `--max-rounds 5` (alias `--max-iters`) | stopped |
| spend reaches a **budget** | `budget $` | `--budget 0.50` | stopped |
| you stop it | `s` after the round, `x` or `s` twice now | Ctrl-C after the round, twice now | stopped |

The grade is the mean over all 28 parameters on a 0 to 1 scale, each taken at the weakest unit of a long text; it is the number the header shows next to the target. It is one scoring, not the two-scoring confirmation the style criterion uses, and the meaning gate and exact-span checks still apply to every candidate, so a high grade cannot come from deleting content. A target the input already meets ends the run before any edit. A limit of 0 (or a blank field) is off.

Stopping after the round lets the tries in flight finish and count. Stop now, and the time limit, drop the tries still in flight (they are discarded, not billed again) but keep every try already scored, then write the report and the best text so far. Exit 0 means the style completion criterion or the target grade was met; 1 means a stopped or failed run. A stopped run can still write its best checked candidate, so read the outcome. A runtime error does not overwrite the requested output. Unknown or invalid provider costs stop editing rather than silently counting as zero.

`--budget` is a stopping target, not a provider-enforced cap. The loop checks accumulated cost between rounds, so current and concurrent requests can overshoot it. `--max-rounds`, `--time-limit`, `--k`, and a smaller number of writers bound experimentation further. Zero budget retains the historical meaning of no limit.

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

`deslop.py` handles the CLI and opens the app. `app.py` is the Textual app (setup screen, model picker, run screen). `providers.py` lists the providers, their models and prices. `runner.py` starts a run and remembers the last settings. `engine.py` owns the editing loop, scorer, writers, and reports. `preservation.py` owns protected spans, academic instructions, semantic question wording, and decision thresholds. `spec.py` handles deterministic style and preservation checks. `units.py` splits and rejoins documents without losing separators. `tui.py` draws the run dashboard with the same profile policy as the optimizer. The original corpus and laboratory scripts remain available for further evaluation.
