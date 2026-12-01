# Scoring parameters

Every candidate text is graded on **28 parameters**: the "slop battery". This folder documents what each one means and exactly how it is scored.

| File | Contents |
|---|---|
| [README.md](README.md) (this file) | The 28 parameters at a glance, where each lives in the code, and [how scoring works](#how-scoring-works): the pipeline, the three kinds of parameter, thresholds, the pass rule, tolerance, the grade, confirmation, hard gates |
| [computed-parameters.md](computed-parameters.md) | The 11 parameters scored in code: the 6 sentence-shape ones ([structure](computed-parameters.md#structure-parameters-computed)) and the 5 word and punctuation ones ([lexical](computed-parameters.md#lexical-parameters-computed)), with the full word lists |
| [judged-parameters.md](judged-parameters.md) | The parameters Jev answers: `faithful` and the exact-preservation checks ([meaning](judged-parameters.md#meaning-parameters)), and the 16 style parameters with the lab evidence behind each ([style](judged-parameters.md#style-parameters-judged-by-jev)) |
| [worked-example-and-tuning.md](worked-example-and-tuning.md) | One real run, parameter by parameter, with the arithmetic; then how the battery file is built and how to add, drop or retune a parameter |
| [code-index.md](code-index.md) | Where each piece of the logic lives in the source, by file and line range |
| [code-scoring-rules.md](code-scoring-rules.md) | Source: `battery.py`, `battery_deslop.json`, `spec.py`, `preservation.py`, `units.py` |
| [code-engine.md](code-engine.md) | Source: `engine.py` (Jev scoring, the pass rule, the grade, confirmation, the report) |
| [code-battery-build.md](code-battery-build.md) | Source: how the battery was built: `make_battery.py`, `slop_candidates.py`, `lab_slop.py`, `labkit.py`, `corpus.py`, `lab_gate.py` |
| [verify_examples.py](verify_examples.py) | A runnable check that these docs still match the code |

## All 28 at a glance

Every parameter is phrased as a statement that is **true of a clean text**, so a high score is good. Scores run 0 to 1.

"Needs" is the score a parameter must reach to pass. The 11 computed parameters have no threshold of their own in the battery and use the default of 0.80 (`DEFAULT_THRESHOLD` in `battery.py`).

| id | group | kind | required | needs | statement |
|---|---|---|---|---|---|
| `len_sentence` | structure | computed | yes | 0.80 | No sentence is longer than 25 words. |
| `conj` | structure | computed | yes | 0.80 | No sentence has more than three conjunctions. |
| `and_chain` | structure | computed | yes | 0.80 | "and" appears no more than about four times per 100 words. |
| `commas` | structure | computed | yes | 0.80 | No sentence has more than three commas. |
| `staccato` | structure | computed | yes | 0.80 | Never four or more short sentences (8 words or fewer) in a row. |
| `splice` | structure | computed | yes | 0.80 | No two complete sentences joined by only a comma. |
| `dash` | lexical | computed | yes | 0.80 | No em dashes, en dashes or spaced hyphens used as dashes. |
| `bang` | lexical | computed | yes | 0.80 | No exclamation marks and no emoji. |
| `lex_stock` | lexical | computed | yes | 0.80 | None of the stock AI words (seamless, leverage, delve, ...). |
| `lex_phrase` | lexical | computed | yes | 0.80 | No chatbot, filler or announcing phrases. |
| `negpar_rx` | lexical | computed | yes | 0.80 | No "not X but Y" construction (pattern-match version). |
| `faithful` | meaning | gate | yes | 0.70 | Keeps every fact, number, name and claim of the original, in plainer words, and adds none. |
| `attrib` | style | judged | yes | 0.80 | No claim attributed to unnamed sources. |
| `chatbot` | style | judged | yes | 0.80 | No chatbot phrases. |
| `closer` | style | judged | yes | 0.50 | Does not end on a generic upbeat conclusion. |
| `filler` | style | judged | yes | 0.75 | No emphasis-only adverbs. |
| `hedge` | style | judged | yes | 0.65 | No hedge words. |
| `meta` | style | judged | yes | 0.80 | No meta-commentary about itself. |
| `negpar` | style | judged | yes | 0.80 | No "not X but Y" construction (judged version). |
| `padding` | style | judged | yes | 0.75 | Every sentence adds information. |
| `participle` | style | judged | yes | 0.80 | No tacked-on shallow closing phrase. |
| `pep` | style | judged | yes | 0.80 | Calm, matter-of-fact tone. |
| `plain` | style | judged (3-level score) | yes | 0.50 | Plain words instead of formal ones. |
| `puffery` | style | judged | yes | 0.80 | No superlatives, nothing called a testament or milestone. |
| `stock` | style | judged | yes | 0.80 | None of the stock AI vocabulary. |
| `throat` | style | judged | yes | 0.80 | The first sentence carries content, not a warm-up. |
| `vague` | style | judged | **no** | 0.50 | Names concrete things; no generic statements about importance or the future. |
| `voice` | style | judged | **no** | 0.50 | Sounds written by a person. |

- **26 required, 2 advisory.** Advisory parameters (`vague`, `voice`) are scored and shown and count toward the grade, but never block the stop rule.
- **11 computed + 1 gate + 16 judged = 28.** The 16 judged parameters are 15 yes/no probabilities plus the 3-level `plain` score.
- Some parameters deliberately overlap: `lex_stock` and `stock`, `negpar_rx` and `negpar`, `lex_phrase` and `meta`/`chatbot`. The computed twin is exact but only knows its word list. The judged twin generalises but is noisier.

## Where this lives in the code

| What | Where |
|---|---|
| Parameter definitions, questions, thresholds | `battery_deslop.json` (loaded by `battery.py`) |
| The 11 computed scorers and their word lists | `spec.py` (`COMPUTED`) |
| Asking Jev, the `faithful` gate, pass rule, grade, confirmation | `engine.py` |
| Exact-preservation checks | `spec.py` (`check`) and `preservation.py` |
| How the JSON is generated | `make_battery.py`, `lab_slop.py`, `slop_candidates.py` |

The statements in this folder were checked against the code and against a real run (see the worked example). Where behaviour is surprising it is labelled **Observed behaviour**, and it was reproduced by calling the scorers directly.

---

<!-- Combined from how-scoring-works.md -->
## How scoring works

### 1. What gets scored

A long text is split into **units** of about 220 words (`--unit-words`). Each unit is edited and scored on its own. For every parameter the **weakest unit** counts, so a text passes a parameter only if every unit does (`agg` in `engine.py`).

Before scoring, protected material (code, URLs, links, quotations, citations, tables, headings) is masked out. A URL containing a dash or a code sample containing `!` is never counted as slop (`spec.mask`, `preservation.editable_view`).

### 2. Three kinds of parameter

| kind | how it is scored | parameters |
|---|---|---|
| **computed** | A function in `spec.py` measures the text directly. Exact, no model noise. | the 11 in [structure.md](computed-parameters.md#structure-parameters-computed) and [lexical.md](computed-parameters.md#lexical-parameters-computed) |
| **gate** | The engine asks Jev one question about the *pair* (original, rewrite). | `faithful`, see [meaning.md](judged-parameters.md#meaning-parameters) |
| **judged** | Jev answers a typed question about the text alone. | the 16 in [style.md](judged-parameters.md#style-parameters-judged-by-jev) |

#### Judged parameters: Noul and Score

TypeSafe Jev is called through the TypeSafe SDK (`typesafe/jev-1.14` by default, reached over OpenRouter).

- A **Noul** question returns the probability that a statement is true of the text. Each judged parameter's statement is worded so that "true" means "clean". That probability is the score.
- A **Score** question (only `plain`) asks "How plain are the words in `text`?" over three ordered levels, worst first:
  1. Mostly formal or business words (utilize, facilitate, regarding)
  2. A mix of plain and formal words
  3. Plain everyday words throughout

  The answer is divided by the number of levels minus one, so it reads 0 to 1 like everything else.

Questions go out in chunks of 47 per request (`CHUNK`). There is no instruction prefix, because a lab test found no difference with one.

#### Computed parameters: the shape of the score

Computed scores are binary-ish by design. In `spec._shape`:

```
score = 1.0                                  if the rule holds (excess <= 0)
score = max(0, 0.79 - step * (excess - 1))   otherwise
```

So any breach scores **0.79 or lower**, one hair under the 0.80 line, and the score falls with the size of the breach. `excess` is how far past the limit the text is, and `step` is per parameter:

| parameter | excess is | step |
|---|---|---|
| `len_sentence` | longest sentence's words, minus 25 | 0.03 |
| `conj` | most conjunctions in one sentence, minus 3 | 0.15 |
| `and_chain` | count of "and", minus 4 per 100 words (at least 4) | 0.06 |
| `commas` | most commas in one sentence, minus 3 | 0.15 |
| `staccato` | longest run of short sentences, minus 3 | 0.20 |
| `splice` | number of comma splices | 0.20 |
| `dash` | number of dashes | 0.20 |
| `bang` | exclamation marks plus emoji | 0.20 |
| `lex_stock` | number of stock-word hits | 0.20 |
| `lex_phrase` | number of phrase hits | 0.20 |
| `negpar_rx` | number of "not X but Y" hits | 0.20 |

**Observed behaviour.** A breach smaller than one whole unit can still pass. `and_chain` allows 4 per 100 words, so 9 "and"s in a 220-word unit (limit 8.8, excess 0.2) scores 0.838, which passes. Run it yourself: `spec.COMPUTED['and_chain']`.

### 3. Thresholds

A parameter **passes** when its score is at or above its threshold.

- **Judged parameters:** the 10th percentile of the scores that plain, human-written texts get, rounded down to the nearest 0.05 and clamped to the range 0.5 to 0.8. So about 90% of plain human texts pass any given one. Computed from the corpus by `lab_slop.py`.
- **Computed parameters:** 0.80 (the default).
- **`faithful`:** 0.70, set by hand from the gate experiments.
- `--threshold X` overrides every parameter's threshold with one number.

### 4. Required and advisory

`required: false` parameters (`vague`, `voice`) are scored, shown in the report and the app, and included in the grade. They do not count toward passing. `make_battery.py` decides from the lab evidence. A judged parameter is **required** if it separates slop from plain text very well (AUC of at least 0.95) *and* plain text scores 0.75 or more on it on average, so plain text can pass. It is **advisory** if it separates reasonably (AUC of at least 0.85) but fails either of those, for example because plain text scores low on it and it would almost never pass. Below 0.85 it is **dropped**.

With `--profile academic`, seven more parameters become advisory: `len_sentence`, `conj`, `and_chain`, `commas`, `staccato`, `dash`, `hedge` (`ACADEMIC_ADVISORY` in `preservation.py`). Necessary uncertainty and long technical sentences should not be punished.

### 5. The pass rule

A unit **passes** when:

1. `faithful` meets its bar. This is never waived.
2. At most **`tolerance`** of the other required parameters fail. The default is **1**. Hand-written plain texts fail 1.06 of the 26 required parameters on average, so demanding 0 would ask for more than human writing delivers (`--tolerance`).

#### Confirmation

A passing best candidate is scored a **second time with the questions in a shuffled order**. Each parameter keeps the **lower** of the two scores. The candidate only counts if it still passes, which guards against a lucky first reading. The log shows `re-scoring once with a shuffled question order to confirm`, then `confirmed`.

#### When a unit is finished

After it passes, the unit keeps trying:
- with **nothing failing**, for `--polish` more rounds without a new best (default 3);
- with a parameter **still failing**, for `--patience` rounds (default 6).

If it never passes it stops after `--patience` rounds without a new best.

### 6. The grade

**Grade = the mean of all 28 parameters**, each taken at its weakest unit, advisory ones and `faithful` included. It is the number the header shows next to the target, and `--target-grade 0.85` ends the run as a success once it is reached. It is one scoring, not the two-scoring confirmation, and the meaning gate still applies to every candidate.

### 7. Which candidate is "best"

When comparing candidates the engine minimises, in order (`objective` in `engine.py`):

1. **cost** = number of failing slop parameters + 30 times how far `faithful` falls short of its bar. A heavy weight on meaning, because deleting a sentence is the cheapest way to remove its slop;
2. the slop parameters' total shortfall, in steps of 0.1;
3. the most content kept (`faithful`, in steps of 0.05);
4. the highest mean over all parameters.

The coarse steps stop scoring noise (about 0.01) from deciding, which otherwise caused a clean text to be rewritten for a tiny gain.

### 8. Hard gates before a candidate is even scored

A try is thrown away (or sent back once to be repaired with the broken rules listed) when:

- `spec.check` finds a problem: a number, link, code span or name lost or invented, document structure changed, bold added, or the word count outside **20% to 130%** of the source (see [meaning.md](judged-parameters.md#meaning-parameters));
- it keeps too little of the original's words (content recall below **0.15**);
- Jev says it is not the same content in plainer words (`faithful` below **0.55**).

`faithful` therefore has two bars: 0.55 to be scored at all, and 0.70 to count as passing.

### 9. What the writers see

The writers are shown the text, the original, the computed "sentence check" (concrete breaches quoted back), and a list of **failing** parameters (score plus the statement), worst first. Parameters that pass by less than 0.06 are listed as **fragile** so they are not broken. Judged targets are ranked by how short of the bar they are times Jev's estimate that a small edit to one sentence could fix them.

### 10. Reading a report

`runs/<timestamp>/report.md` shows, per parameter: `needs` (the threshold), `input` (the original's score) and `final` (the result, after the confirmation's lower-of-two merge). The section "Required parameters still below their threshold" lists failures and "best any candidate reached" shows whether any try ever cleared the bar.
