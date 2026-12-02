# deslopify-me

Edit formulaic prose while preserving what it says. Writer models propose edits; TypeSafe Jev supplies typed judgments; code decides which candidates can replace the source.

**All 31 parameters are mandatory in both profiles.** A result passes only when every parameter clears its own explicit floor, all preservation checks pass, and the exact assembled output completes final validation. A high mean cannot compensate for a failed or missing parameter.

For academic papers, use `--profile academic` to give the judge and writers scholarly context. Both profiles protect quotations, citations, references, tables, and numeric occurrences and require bidirectional meaning review. The tool does not verify the truth of the source or determine its authorship.

The current floors are **provisional policy choices**, not empirically validated guarantees. Each battery entry records its rubric, scope, floor origin and calibration status. The calibration workflow below is how those floors acquire independent evidence.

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
- **Watching a run.** The text panel shows the best text as a word diff: struck-through words were cut, green words are new, and the words the latest winning edit wrote glow and fade over a few seconds. `v` cycles the view: changes since the input, the latest winning edit alone, or the clean text. Under it, *writers at work* gives every try of the round a lane: its writer, its step (write, gates, meaning, score; a ✘ marks where a rejected try stopped), how long it has run, and, while the writer streams, the words it is writing. `→`/`←` spotlight one try in the text panel (live while it writes, then as a diff against the text it started from; the try that produced the best is marked ★); `0` returns to the best text. The header draws failing parameters over the rounds, how much of the input has been edited, and announces each new best; parameters a new best fixed are marked ★ (▼ if it broke one). `TEXTUAL_ANIMATIONS=none` turns the fading and blinking off.
- The last team, writing preferences and search limits are remembered in `~/.config/deslopify-me/settings.json`, never a key or an input document.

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

The TypeSafe SDK points to OpenRouter and pins the default judge to `typesafe/jev-1.14-20261014`. Runtime and laboratory code share that default. `--jev-model` (or the judge menu in the app) chooses another compatible model; changing the judge does not carry an old calibration over to the new configuration. The writer defaults remain DeepSeek V4 Flash and Mistral Nemo with provider price filters. Availability can change.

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
- Accept a candidate only when every meaning judgment reaches its floor and the overall fidelity parameter passes. Uncertain, missing, invalid, and failed judgments do not become approval; the source remains available.
- Keep every style parameter mandatory. Contextual rubrics allow necessary uncertainty, technical terms, genuine contrasts, legitimate lists and purposeful punctuation. Deterministic signals identify possible defects rather than declaring every occurrence wrong.
- Preserve unit separators, then assess the complete assembled document for style and meaning before returning a passing result.

The exact recognizer covers common Markdown and citation forms. It is not a complete Markdown, APA, or document-format parser. Numerical string checks do not bind every number to its entity, measure, unit, or time period; the semantic checks address those relationships but are fallible. Review consequential academic edits. See [academic-safety.md](docs/academic-safety.md) for the policy and its limits.

`--profile general` is the default. It has the same mandatory parameter coverage and bidirectional semantic admission checks as academic mode; the profile changes the writing context, never which rules may be skipped. The meaning check is told which stock wording it detected in each source sentence (the stock-word, stock-phrase, “not merely X; rather Y” frame, padding-transition and intensifier patterns; a contrast is listed by its frame words only); dropping that wording and the generic framing it carries does not count as an omission, but every claim it decorates must remain, and a listed word with a specific technical meaning stays substantive.

## Results and stopping

A normal CLI run writes under `runs/<timestamp>/`:

- `input.txt`: the original input.
- `best.txt` and `report.md`: the best checked candidate and run outcome when scoring occurred.
- `history.json` and `events.jsonl`: scores, candidates, rejected attempts and typed evidence.
- `evaluation.json`: the returned-text evaluation, final verification and scoring-policy metadata.
- `requests/`: credential-free TypeSafe request and response payloads.

`events.jsonl` records every step of the run. `run_start` and `run_end` hold the settings, floors and outcome. Each try gets one `try` event with:

- its outcome: a writer error, the content gates, a duplicate, the meaning audit or scored;
- the seconds it spent in each stage (preparing the prompt, waiting for a writer slot, writing, repair, the audit, scoring, re-checks);
- the writer's latency, tokens and finish reason;
- the audit questions it failed;
- the parameters it fixed and broke.

A writer error keeps its HTTP status, the provider's message and allow-listed rate-limit headers. Each `jev_call` records how long a Jev request waited for a slot, how long it ran and what it cost. Each `round` records its duration and how its tries ended. `writer_skipped` records a writer being dropped, after three errors in a row for each copy of it on the team. `writers_unreachable` and `writers_throttled` record rounds that got no writer call through, or mostly throttled calls. Such a round waits as long as the provider's `Retry-After` asks, up to two minutes, and does not use up patience.

`observe.py` turns those events into an explanation of the run:

```bash
uv run python observe.py report runs/<timestamp>
```

It works the same on a benchmark directory. `watch` instead of `report` opens a live, scrollable view (`watch.py`). It lists every text with bars for parameters passing and writer calls that succeeded. For the selected text it shows what is happening now (the current round's tries, or a countdown while waiting out a rate limit), patience left per unit, where tries ended and the latest log lines. Keys: arrows select, `f` follows the running text, `j`/`k` scroll, `q` quits. It first says whether the run measured the deslopper. A run is **invalid** when its writers never got through, so its "unchanged" output says nothing about deslopping. It is **degraded** when more than 20% of writer calls failed, a writer was skipped or a round got no call through. The benchmark writes this verdict into `summary.md` and saves each text's report as `observe.txt`.

A passing result and a search limit are different outcomes:

| ends the run | app | CLI | outcome |
|---|---|---|---|
| all mandatory floors, preservation and final document validation pass | always on | mandatory | `PASS` |
| no further improvement | patience | `--patience 6` | stopped unless final validation passes |
| a **time limit** passes (a round in progress is cut) | `minutes` | `--time-limit 90s` / `5m` / `1h` | stopped |
| a **round limit** | `rounds` | `--max-rounds 5` (alias `--max-iters`) | stopped |
| spend reaches a **budget** | `budget $` | `--budget 0.50` | stopped |
| you stop it | `s` after the round, `x` or `s` twice now | Ctrl-C after the round, twice now | stopped |

The displayed mean is diagnostic. It is not a percentage of writing quality and has no authority to approve a result. `--target-grade` is retained only as an optional polishing aim after all mandatory floors pass. `--polish` defaults to 0 to avoid unnecessary rewrites. Parameters scoring within 0.05 of their floor, and Score answers given with low confidence, are re-asked before they decide anything: agreeing readings settle at the lower one and a split goes to the median of three. During the search this happens only when every remaining failure of a try is that close, so one noisy reading cannot block an otherwise passing try. Re-asking with shuffled question order checks stability; it is not an independent judge. The separate final assessment evaluates the complete returned document, re-checks its near-floor readings the same way, and is bound to its SHA-256 hash.

Every score must be present, finite, within its valid range and of the expected response type. For the ordinal `plain` rubric, acceptance uses the probability assigned to acceptable levels, not the normalized expected level. Missing answers and uncertainty block approval. A document containing only protected material is returned unchanged with `NO_EDITABLE_CONTENT`, not a fabricated 31/31 pass.

Stopping after the round lets the tries in flight finish and count. Stop now, and the time limit, drop the tries still in flight but keep safely admitted candidates. Exit 0 means the full acceptance contract passed; 1 means it did not, including incomplete and protected-only inputs. A stopped run can write a preserved candidate or the original while returning nonzero. A candidate that failed semantic admission cannot become the fallback. A runtime error does not overwrite the requested output. Unknown or invalid provider costs stop editing rather than silently counting as zero.

`--budget` is a stopping target, not a provider-enforced cap. The loop checks accumulated cost between rounds, so current and concurrent requests can overshoot it. `--max-rounds`, `--time-limit`, `--k`, and a smaller number of writers bound experimentation further. Zero budget retains the historical meaning of no limit.

Other options include `--allow`, `--audience`, `--patience`, `--polish`, `--unit-words`, and `--system-file`. Allowed terms are shared by candidate detection, judgment context and writer feedback. `--audience "statistics researchers"`, for example, supplies the intended reader; the default `source` preserves the source's implied audience. A custom system prompt still receives preservation instructions. `--tolerance` accepts only 0, and supplying `--threshold` is an error. Change explicit floors through a versioned battery; a custom battery must retain every mandatory ID. Existing saved tolerance and global-threshold overrides are migrated to the strict policy.

See [acceptance-policy.md](docs/acceptance-policy.md) for the full acceptance contract and [research-and-policy.md](docs/research-and-policy.md) for the design rationale and primary sources.

## Calibrating floors

Use separately labeled document families for rubric development, threshold calibration and a frozen final evaluation. All variants of an original must stay in one split. Each record needs labels and scores for all 31 parameters, provenance, genre/length information and the scoring configuration fingerprint. Select explicit false-acceptance and false-rejection targets before inspecting test results.

```sh
uv run python calibration.py labeled-evaluations.jsonl --out calibration-report.json --max-false-accept 0.05 --max-false-reject 0.10
uv run python make_battery.py --calibration calibration-report.json
```

These example risk targets are policy inputs, not universal recommendations. The report includes per-rule error rates and intervals, reliability diagnostics and full-document conjunction results. Thresholds are selected on the calibration split; the frozen test split cannot tune them. AUC cannot remove a requirement or make it advisory. Insufficient evidence leaves calibration pending and cannot generate a validated battery.

To exercise the reporting code without APIs or human data:

```sh
uv run python calibration.py tests/fixtures/calibration-diagnostic.jsonl --out /tmp/deslop-calibration-diagnostic.json --max-false-accept 0.05 --max-false-reject 0.10 --diagnostic
```

The checked-in fixtures are synthetic diagnostics with illustrative scores. They test the workflow and cannot establish model accuracy, certify floors or replace human-reviewed evaluation. See [calibration.md](docs/calibration.md) for the data contract and interpretation.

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

The 31 scoring parameters, the question each asks and the fix each gives writers are documented in [docs/parameters/](docs/parameters/README.md).

`deslop.py` handles the CLI and opens the app. `app.py` is the Textual app. `providers.py` lists providers, models and prices. `runner.py` starts a run and remembers settings. `engine.py` owns the editing loop, scorer, writers and reports; `evaluation.py` owns strict typed evidence and acceptance. `battery.py` validates and versions the mandatory contract. `preservation.py` owns protected spans and bidirectional semantic audits. `spec.py` provides shared prose analysis, localized candidate findings and exact checks. `units.py` splits and rejoins documents without losing separators. `tui.py` draws the dashboard (word diffs, writer lanes, the latest edit's glow); [tui-research.md](docs/tui-research.md) records why it uses rich, Textual and `difflib` and no further library. `observe.py` explains a run or a benchmark from its events, and `watch.py` shows one live. `calibration.py` evaluates labeled data, and `make_battery.py` only promotes validated calibration evidence. The legacy corpus and lab scripts remain exploratory tools.
