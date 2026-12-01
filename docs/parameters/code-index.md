> **Historical.** This page describes an earlier, pre-mandatory version of the scorer (28 parameters, rubric 2.0 or older). The current 56-parameter rubric is documented in [README.md](README.md).

# Source code for the scoring logic

Read-only **snapshot copies** of the files that implement the parameters, taken at commit `4eadaaf`. They are byte-identical to the originals in the repository root at that commit. They are embedded here, line for line, in fenced code blocks in [code-scoring-rules.md](code-scoring-rules.md), [code-engine.md](code-engine.md) and [code-battery-build.md](code-battery-build.md). The one exception is `verify_examples.py`, which stays a runnable script in this folder.

- **Read these; do not edit or run them.** Several import files that are not copied here (`engine.py` also uses `providers.py`, `state.py` and others). Edit the originals in the repository root.
- **They will drift.** Once the originals change, these copies do not. [verify_examples.py](verify_examples.py) is the drift check: it imports the *live* `spec.py` and re-derives every computed number quoted in this documentation. Run it after changing scoring code:

```bash
python3 -I docs/parameters/verify_examples.py
```

It makes no API calls. It prints `ALL OK` and exits 0 when the docs still match the code, and exits 1 on a mismatch.

Line numbers below are those of the original files, which are also the line numbers inside each file's code block.

## Where each piece of logic lives

### The parameters themselves

| What | File | Lines |
|---|---|---|
| All 28 parameter definitions: question, kind, threshold, required, source, evidence | [battery_deslop.json](code-scoring-rules.md#battery_deslopjson) | whole file |
| The `Param` data model, default threshold 0.80, the loader | [battery.py](code-scoring-rules.md#batterypy) | whole file |

### The 11 computed parameters (structure and lexical)

All in [spec.py](code-scoring-rules.md#specpy):

| What | Lines |
|---|---|
| Masking protected text; `prose_sentences` (which text counts as a sentence) | 37 to 91 |
| Word lists and hit counters: `STOCK_RX`, `PHRASE_RX`, `NEGPAR_RX`, `TRANSITION_RX`, `CONJ_RX`, `FILLER_RX`, `stock_hits`, `phrase_hits`, `negpar_hits` | 99 to 143 |
| Limits (25 words, 3 conjunctions, 4 "and" per 100 words, 3 commas, runs of 4 short sentences) | 147 to 151 |
| `_shape`: the score curve (1.0, or 0.79 falling with the size of the breach) | 154 to 156 |
| Comma-splice detector | 173 to 195 |
| Dash and exclamation/emoji counters | 198 to 204 |
| **`COMPUTED`**: the 11 scorers and their step constants | **217 to 229** |
| `sentence_report`: the breaches quoted back to the writers | 232 to 263 |

### The meaning parameter and the exact checks

| What | File | Lines |
|---|---|---|
| `faithful` question, `FAITHFUL_MIN` (0.55), `RECALL_MIN` (0.15) | [engine.py](code-engine.md#enginepy) | 45 to 53 |
| Asking Jev the `faithful` question | [engine.py](code-engine.md#enginepy) | 261 to 266 |
| `faithful` applied to a unit (1.0 for the unchanged source) | [engine.py](code-engine.md#enginepy) | 824 to 828 |
| Where a try is rejected: `spec.check`, content recall, `faithful` below 0.55 | [engine.py](code-engine.md#enginepy) | 1037 to 1090 |
| Numbers, code spans, names, `Source`, content recall, `normalize`, **`check`** (the exact gates, length range) | [spec.py](code-scoring-rules.md#specpy) | 267 to 440 |
| Protected spans (code, links, quotes, citations, tables, headings, references) and `exact_problems` | [preservation.py](code-scoring-rules.md#preservationpy) | 39 to 82 |
| Academic profile: advisory set, 0.85 / 0.30 audit bars, the per-sentence and per-citation questions | [preservation.py](code-scoring-rules.md#preservationpy) | 85 to 177 |

### The 16 judged parameters (Jev)

| What | File | Lines |
|---|---|---|
| `CHUNK` (47 questions per request), `JEV_KINDS` | [engine.py](code-engine.md#enginepy) | 34, 152 |
| `JevScorer.questions` (Noul vs Score, shuffled order) and `.score` (normalising a Score to 0..1) | [engine.py](code-engine.md#enginepy) | 241 to 259 |
| `fixability`: Jev's estimate that a small edit fixes a failing parameter | [engine.py](code-engine.md#enginepy) | 287 to 296 |

### Passing, the grade and the stop rule

| What | File | Lines |
|---|---|---|
| `Config` defaults (tolerance 1, patience 6, polish 3, k 12, budget) | [engine.py](code-engine.md#enginepy) | 57 to 91 |
| `RulePolicy`: the bar for each parameter, and which are required (academic advisory) | [engine.py](code-engine.md#enginepy) | 95 to 107 |
| `req`, `_slop_fails`, `_faith_short`, **`objective`**, `n_failing`, **`passes`**, `mean`, **`grade_of`** | [engine.py](code-engine.md#enginepy) | 595 to 640 |
| Weakest unit per parameter (`agg`) | [engine.py](code-engine.md#enginepy) | 837 to 840 |
| **`settle`**: the shuffled-order confirmation, polish and patience | [engine.py](code-engine.md#enginepy) | 891 to 923 |
| What the writers are shown: failing, fragile, the sentence check | [engine.py](code-engine.md#enginepy) | 560 to 586 |
| Splitting a long text into units | [units.py](code-scoring-rules.md#unitspy) | 15 to 52 |
| The report (`needs`, `input`, `final`) | [engine.py](code-engine.md#enginepy) | 1183 to end |

### Where thresholds and the battery come from

| What | File | Notes |
|---|---|---|
| Candidate phrasings per parameter, and which injector adds the pattern | [slop_candidates.py](code-battery-build.md#slop_candidatespy) | includes the screened-out `active`, `rhythm`, `oneidea` |
| The screening: AUC of plain text vs injected text; threshold = 10th percentile, rounded down to 0.05, clamped to [0.5, 0.8] | [lab_slop.py](code-battery-build.md#lab_sloppy) | `select()`, threshold at line 114 |
| The injectors, `auc`, and the lab harness | [labkit.py](code-battery-build.md#labkitpy) | |
| The plain-text corpus the screening runs on | [corpus.py](code-battery-build.md#corpuspy) | |
| Required / advisory / dropped rules; the computed parameters and `faithful` definitions | [make_battery.py](code-battery-build.md#make_batterypy) | |
| Evidence behind the `faithful` bar (13 pairs vs 49 meaning-breaking variants) | [lab_gate.py](code-battery-build.md#lab_gatepy) | |
