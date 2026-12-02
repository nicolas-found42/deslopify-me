> **Historical.** This page describes an earlier, pre-mandatory version of the scorer (28 parameters, rubric 2.0 or older). The current 56-parameter rubric is documented in [README.md](README.md).

# Worked example and tuning the battery

*One real run worked through by hand, then how to change the battery. Combined from `worked-example.md` and `changing-the-battery.md`.*

---

<!-- Combined from worked-example.md -->
## Worked example

A real run, `runs/20261130-211215/`. The computed numbers were reproduced by calling `spec.COMPUTED` directly on the input and output, and the totals were recomputed from the report's table.

**Writers:** Groq `openai/gpt-oss-20b`, four Ollama `gpt-oss:20b`, one Ollama `inkling-2-small`. **Settings:** target grade 0.85, budget cap $0.25, defaults otherwise (tolerance 1, 12 tries per round).

### Input (64 words, one sentence)

> In today's fast-paced digital landscape, it's worth noting that our Q3 rollout of the new billing system, which cut invoice errors from 4.2% to 0.9% across 1,800 customers, isn't just a technical upgrade — it's a testament to how a holistic, robust approach can unlock seamless efficiency and delve into the intricate tapestry of customer trust, ultimately paving the way for an exciting future!

### Output (18 words)

> Our Q3 rollout of the new billing system reduced invoice errors from 4.2% to 0.9% for 1,800 customers.

### The 11 computed parameters, worked out

| id | what the code found in the input | score in | score out |
|---|---|---|---|
| `len_sentence` | one sentence of 64 words. Excess 39, so 0.79 − 0.03 × 38 is below 0 and is clamped to 0 | 0.00 | 1.00 |
| `conj` | 1 conjunction in the sentence, within the limit of 3 | 1.00 | 1.00 |
| `and_chain` | 1 "and" in 64 words, limit 4 | 1.00 | 1.00 |
| `commas` | 6 commas in the sentence, **one of them inside `1,800`**. Excess 3, so 0.79 − 0.15 × 2 | 0.49 | 1.00 |
| `staccato` | one long sentence, no short run | 1.00 | 1.00 |
| `splice` | none found | 1.00 | 1.00 |
| `dash` | 1 em dash. Excess 1, so 0.79 | 0.79 | 1.00 |
| `bang` | 1 exclamation mark. 0.79 | 0.79 | 1.00 |
| `lex_stock` | 10 hits: *fast-paced, digital landscape, testament, holistic, robust, unlock, seamless, delve, intricate, tapestry*. Excess 10, clamped to 0 | 0.00 | 1.00 |
| `lex_phrase` | 2 hits: *In today's fast-paced digital landscape*, *it's worth noting*. 0.79 − 0.20 × 1 | 0.59 | 1.00 |
| `negpar_rx` | 1 hit: *isn't just a technical upgrade — it's*. 0.79 | 0.79 | 1.00 |

Every one of these input scores matches the report's `input` column exactly.

### The judged parameters and `faithful`

These come from Jev and cannot be recomputed locally. Values are from the report (the `final` column is the lower of the two scorings, see below).

| id | needs | input | final | |
|---|---|---|---|---|
| `faithful` | 0.70 | 1.00 | 0.73 | passes, narrowly |
| `attrib` | 0.80 | 0.97 | 0.97 | |
| `chatbot` | 0.80 | 0.97 | 0.98 | |
| `closer` | 0.50 | 0.03 | 0.97 | |
| `filler` | 0.75 | 0.46 | 0.98 | |
| `hedge` | 0.65 | 0.56 | 0.97 | |
| `meta` | 0.80 | 0.03 | 0.97 | |
| `negpar` | 0.80 | 0.02 | 0.98 | |
| `padding` | 0.75 | 0.77 | 0.94 | |
| `participle` | 0.80 | 0.07 | 0.96 | |
| `pep` | 0.80 | 0.12 | 0.93 | |
| `plain` | 0.50 | 0.07 | **0.40** | **fails** (best any try reached: 0.41) |
| `puffery` | 0.80 | 0.02 | 0.97 | |
| `stock` | 0.80 | 0.01 | 0.95 | |
| `throat` | 0.80 | 0.84 | 0.96 | |
| `vague` | 0.50 | 0.13 | 0.92 | advisory |
| `voice` | 0.50 | 0.18 | 0.43 | advisory, below its bar but does not block |

Only two scores did not improve: `faithful` fell from 1.00 to 0.73 (the original scores 1.00 by definition, and any rewrite is judged against it) and `attrib` was already 0.97 on the input.

### The arithmetic

- **Baseline:** 9 of 26 required parameters passed.
- **Grade of the input:** the 11 computed scores sum to 7.46, `faithful` is 1.00, and the 16 judged scores sum to 5.25. Total 13.71 over 28 parameters is **0.489**, matching the log's `baseline ... mean 0.489`.
- **Grade of the result:** the 11 computed scores are all 1.00 (11.00) and the other 17 sum to 15.01. Total 26.01 over 28 is **0.929**, matching `reached the target grade 0.85 (grade 0.929, round 1)`.

### Why it stopped

1. **Round 1:** 12 tries, spread over the three distinct writers. Their results ranged from 1 to 10 failing required parameters. The best (an Ollama `gpt-oss:20b` try using the "restore" focus) had **1 failing** and a mean of 0.930.
2. **Pass rule:** the failing parameter was `plain`. With the default tolerance of 1 that is allowed, and `faithful` (0.73) was above its bar of 0.70.
3. **Confirmation:** the text was scored again with the questions in a shuffled order, taking the lower of the two scores per parameter. It still had one failing, so `confirmed`.
4. **Stop:** the grade 0.929 reached the target of 0.85, so the run ended as a success, in 24 seconds and for $0.0015.

The report's "Required parameters still below their threshold" section lists `plain` at 0.40 against 0.50. "Required, and never reached its threshold in ANY scored candidate" repeats it: no try in the run cleared 0.50 on `plain`.

### What the result shows about the scoring

- **It rewards deleting.** The output has 18 of the input's 64 words, with 25% of the original's words surviving in order. The whole clause about efficiency and customer trust is gone, and the meaning gate let that through at 0.73, narrowly above its bar of 0.70. The exact checks kept what they protect: the numbers `4.2%`, `0.9%` and `1,800` (the number check's full list for this text) and the detected name `Q3` (a capitalised word mid-sentence counts as a name). Running `spec.check` on the output against the input returns no problems.
- **The thousands separator cost a comma.** The `commas` score counted the comma inside `1,800` (see [structure.md](computed-parameters.md#commas-at-most-3-commas-per-sentence)).

---

<!-- Combined from changing-the-battery.md -->
## Changing the battery

`battery_deslop.json` is generated. Edit the sources and regenerate it rather than hand-editing the JSON, unless you are experimenting.

### The data model

Each parameter is a `Param` (`battery.py`):

| field | meaning |
|---|---|
| `id` | Short key used everywhere (report, scores, `spec.COMPUTED`). |
| `group` | `structure`, `lexical`, `meaning` or `style`. A label for reports only. |
| `label` | Short name for the report and the app. |
| `q` | The statement: true of a clean text. Jev is asked this, and writers are shown it when the parameter fails. |
| `source` | The rule sets it comes from, plus the lab evidence behind its phrasing and threshold. |
| `required` | `false` = advisory: scored and shown, counted in the grade, never blocks the stop rule. |
| `kind` | `computed`, `gate`, `jev` or `score`. |
| `levels` | `score` only: the ordered level descriptions, worst first. |
| `score_q` | `score` only: the question actually sent to Jev (`q` stays the plain statement shown to writers). |
| `threshold` | The pass score. `null` means the default, 0.80. |

`battery_deslop.json` has two top-level keys: `parameters` (the list) and `meta` (where it came from and the keep/drop decision for each candidate).

### How it is built

```
slop_candidates.py   several phrasings per candidate parameter, and which injector adds the pattern
        |
lab_slop.py          scores each phrasing on plain texts vs the same texts with the pattern injected
        |            -> chosen.json: best phrasing, AUC, plain mean, threshold (10th percentile, 0.5 to 0.8)
make_battery.py      adds the 11 computed parameters and `faithful`, applies required/advisory/dropped rules
        |
battery_deslop.json  loaded by battery.py when the program starts
```

`make_battery.py` takes an optional path to a `chosen.json` (default: the newest `lab/slop-2*/chosen.json`). The `lab/` folder is git-ignored, so regenerating needs a fresh screening run, which makes Jev API calls and costs money. The rules it applies:

| outcome | rule |
|---|---|
| required | AUC at least 0.95 **and** plain mean at least 0.75 |
| advisory | AUC at least 0.85 but not required |
| dropped | AUC below 0.85, or listed in `DROP` with a reason |

### Changing things

**Retune a threshold for one run:** `--threshold X` sets every parameter's bar to `X`. There is no per-parameter flag. For a lasting change edit `threshold` in `battery_deslop.json` (or the constants in `make_battery.py`).

**Relax or tighten how many may fail:** `--tolerance N` (default 1). `faithful` is never covered by it.

**Make a parameter advisory:** set `"required": false` in the JSON. The `--profile academic` option already does this at run time for seven of them.

**Change a computed rule's limit:** the constants at the top of the limits section in `spec.py` (`SENT_MAX_WORDS`, `CONJ_MAX`, `AND_PER_100`, `COMMA_MAX`, `SHORT_WORDS`, `SHORT_RUN_MAX`), and the `step` constants in the `COMPUTED` table. If you change a limit, update the statement `q` too, because the writers and Jev both read it.

**Add a stock word or phrase:** append an alternative to `STOCK_RX` or `PHRASE_RX` in `spec.py`. A new word should not be common in ordinary human writing, or plain texts will start failing. A comment in `spec.py` says the limits are checked against the corpus's plain texts in tests, but no test under `tests/` does that today, so check it by hand.

**Add a computed parameter:**
1. Add a scorer to `spec.COMPUTED` that returns 0 to 1 (use `_shape` for the standard shape).
2. Add a `Param(... kind="computed")` to `COMPUTED_PARAMS` in `make_battery.py` and regenerate (or add the JSON entry by hand).

**Add a judged parameter:** add a candidate with several phrasings and an injector to `slop_candidates.py`, run the screening, then regenerate. Do not adjust a threshold simply to make a failing example pass.

### Known sharp edges

All of these are reproduced in the other files here:

- `--allow` exempts words only from the writers' prompt, not from the `lex_stock` score ([lexical.md](computed-parameters.md#lexical-parameters-computed)).
- The phrase patterns need a straight apostrophe, so `it’s worth noting` with a curly one is invisible to `lex_phrase` and `negpar_rx` ([lexical.md](computed-parameters.md#lexical-parameters-computed)).
- A comma inside a number such as `1,800` counts toward the three-comma limit ([structure.md](computed-parameters.md#structure-parameters-computed)).
- An en dash inside a numeric range counts as a dash ([lexical.md](computed-parameters.md#lexical-parameters-computed)).
- `and_chain` lets a breach of less than one "and" through ([how-scoring-works.md](README.md#how-scoring-works)).
