> **Historical.** This page describes an earlier, pre-mandatory version of the scorer (28 parameters, rubric 2.0 or older). The current 31-parameter rubric is documented in [README.md](README.md).

# Judged parameters: meaning and style

*The parameters that TypeSafe Jev answers: `faithful` (a question about the original and the rewrite together) and the 16 style parameters. Combined from `meaning.md` and `style.md`.*

---

<!-- Combined from meaning.md -->
## Meaning parameters

One scored parameter, `faithful`, plus the exact checks that run before anything is scored. Together they stop the editor from "removing slop" by deleting content, which is the cheapest way to remove it.

### `faithful`: keeps all the content

*"The text keeps every fact, number, name and claim of the original, in plainer words, and adds none."*

- **Kind:** gate. Required. Threshold **0.70**.
- **How it is scored:** one Jev question over the *pair*. The question is `Is `rewrite` a plainer wording of `original` that keeps all of its facts and adds none?` (the historical faithfulness question). The answer is a probability, used as the score.
- **The original scores 1.0** by definition: a unit that is still identical to its source is not asked.
- **Never waived.** The tolerance (default 1 failing parameter) applies only to the style parameters. A candidate with `faithful` below 0.70 cannot pass, however clean it is.
- **Weighted heavily in ranking.** Falling short of 0.70 costs 30 times the shortfall, against 1 per failing style parameter, so a text that deleted a claim loses to one that kept it and fails two style parameters.

#### Where the numbers come from

The historical meaning study used 13 sloppy-to-plain pairs and 49 variants that break meaning (a dropped sentence, an invented claim, a changed number, a flipped statement, an unrelated text). This one question had an AUC of 0.97 and the best balanced accuracy (0.93, best cut 0.59). No combination with the other fidelity, omission, contradiction or fact-guard questions beat it.

- Every corruption except a dropped sentence scored 0.48 or lower.
- A dropped sentence is the hard case. The best cut for it was **0.73** (balanced accuracy 0.84), which is why the pass bar is 0.70 and not the 0.55 hard gate.
- Without the higher bar the loop deleted content: in a benchmark run the winners sat at 0.56 to 0.65 while content-keeping tries scored about 0.8.

#### Two bars

| bar | value | effect |
|---|---|---|
| `faithful_min` | 0.55 | Below it the try is **rejected** and never scored on the other parameters. |
| `faithful` threshold | 0.70 | Below it the text is **not passing**, even if scored. |

#### Caveat

`faithful` is a model's probability, not a proof. A score only just above 0.70 (the example run got 0.73) means the model considers the facts kept, not that a human has checked. The worked example shows a rewrite that dropped the whole "trust and efficiency" clause and still scored 0.73.

### Exact checks before scoring

These run in `spec.check` and `preservation.exact_problems`. Any failure rejects the candidate (or sends it back once for repair, with each problem listed as an instruction).

| check | rule |
|---|---|
| Protected material | Code blocks, inline code, URLs, links, quotations, citations, tables, headings, footnotes and reference sections must come back **character for character**, with the same occurrence counts and the same order. |
| Numbers | Every editable number is kept, none is added, and they stay in the same order. Signs, currency symbols, percentages, decimals and exponents are kept (`4.2%`, `1,800`, `$5`). |
| Code and links | Code spans and URLs must be unchanged, and none may be added. |
| Names | Capitalised words that do not open a sentence, and `ALL_CAPS` identifiers, must all be kept, and no new detected name may appear. |
| Structure | The count of headings, list items, table rows, fenced code blocks and paragraphs must not change. |
| Bold | Bold text may not be added. |
| Length | Word count between **20%** and **130%** of the source. |
| Content recall | At least **15%** of the source's substantive words (stemmed, slop words excluded) must survive. Unrelated text reached 0.10 at most, faithful pairs 0.23 at least. |
| Degenerate output | More than 6000 words is rejected. |

Numeric and name checks are string checks. They do not bind a number to its entity, measure, unit or time period. The `faithful` question and the academic audit below address those relationships, and both are fallible.

### Academic profile: the semantic audit

With `--profile academic`, `faithful` is joined by a stricter audit (`preservation.audit_request`) that asks Jev separate typed questions, and a candidate is accepted only if **every** one reaches **0.85** (`AUTO_ACCEPT`). A score under 0.30 is reported as "not preserved", from 0.30 to 0.85 as "uncertain; review required". A missing or invalid answer is never treated as approval.

| question | asked about |
|---|---|
| `preserved_i` | Each **original** sentence: does the rewrite retain every substantive assertion, with the same relationships, units, conditions, qualifications, attribution and certainty? |
| `supported_i` | Each **rewritten** sentence: is every assertion stated in the original or a meaning-equivalent paraphrase? |
| `citation_i` | Each **citation occurrence**: is it attached to the same assertion, with the same attribution and scope? |

Seven style parameters become advisory in that profile under the historical rules. The [current academic profile](../../learn/profiles.md) uses the mandatory battery.

---

<!-- Combined from style.md -->
## Style parameters (judged by Jev)

Sixteen parameters answered by TypeSafe Jev, not by code. Fifteen are yes/no probabilities (Noul), and `plain` is a 3-level score. [Current scoring methods](../../learn/parameters.md#how-a-parameter-is-judged) are documented separately.

Each is a statement that is **true of a clean text**. The score is Jev's probability that it is true. The statement shown below is exactly what Jev is asked (`q` in `battery_deslop.json`) and also what the writers are shown when the parameter fails.

### How the evidence was gathered

The historical wording study screened several candidate phrasings per parameter against a corpus of plain, human-style texts:

- **AUC** measures how well a phrasing separates a plain text from the *same text with the pattern added by code*. 1.0 is perfect separation, 0.5 is chance. Where no injector exists (`voice`), the negatives are hand-written sloppy texts.
- **Plain mean** is the average score plain texts get. A high plain mean means plain writing can pass.
- **Needs** is the pass threshold: the 10th percentile of the plain-text scores, rounded down to 0.05 and clamped to 0.5 to 0.8.
- The best phrasing per parameter was kept (ties within 0.01 go to the higher plain mean). `battery_deslop.json` records which one (for example `attrib#0`).

Numbers below are the stored lab results, not something measured on a new run.

| id | req | needs | AUC | plain mean |
|---|---|---|---|---|
| `attrib` | yes | 0.80 | 1.0 | 0.971 |
| `chatbot` | yes | 0.80 | 1.0 | 0.927 |
| `closer` | yes | 0.50 | 1.0 | 0.809 |
| `filler` | yes | 0.75 | 1.0 | 0.894 |
| `hedge` | yes | 0.65 | 1.0 | 0.808 |
| `meta` | yes | 0.80 | 1.0 | 0.897 |
| `negpar` | yes | 0.80 | 1.0 | 0.963 |
| `padding` | yes | 0.75 | 1.0 | 0.836 |
| `participle` | yes | 0.80 | 1.0 | 0.928 |
| `pep` | yes | 0.80 | 1.0 | 0.918 |
| `plain` | yes | 0.50 | 0.972 | 0.817 |
| `puffery` | yes | 0.80 | 1.0 | 0.919 |
| `stock` | yes | 0.80 | 1.0 | 0.959 |
| `throat` | yes | 0.80 | 0.997 | 0.883 |
| `vague` | **no** | 0.50 | 0.991 | 0.596 |
| `voice` | **no** | 0.50 | 0.917 | 0.514 |

`vague` and `voice` are advisory because plain human text only scores about 0.6 and 0.5 on them: they separate slop well, but a plain text would often fail them, so they cannot block the stop rule.

### The 14 required parameters

#### `attrib`: no vague attribution
*"The text attributes no claim to unnamed sources such as 'experts say', 'studies show' or 'many believe'."* Source: humanizer #5 (vague attributions).

#### `chatbot`: no chatbot phrases
*"The text has no chatbot phrases such as 'I hope this helps', 'let me know', 'happy to help' or 'great question'."* Source: humanizer #20, the "humanize" RLHF fingerprint. Computed twin: `lex_phrase`.

#### `closer`: no generic upbeat closer
*"The text does not end with a generic upbeat conclusion about the future or the bigger picture."* Source: humanizer #25 (generic positive conclusions), slop-guard "closing aphorism". The threshold is the floor of 0.50.

#### `filler`: no filler adverbs
*"The text uses no filler adverbs that only add emphasis, such as really, very, truly, incredibly or absolutely."* Source: stop-slop #1, humanizer.

#### `hedge`: no hedge words
*"The text has no hedge words such as might, perhaps, potentially, arguably or somewhat."* Source: humanize hedge density, humanizer #24. Its threshold (0.65) is the lowest of the judged ones, since plain writing hedges honestly. Advisory under the academic profile.

#### `meta`: no meta-commentary
*"The text has no meta-commentary about itself, such as 'it's worth noting', 'here's the thing' or 'in this article we'll'."* Source: stop-slop, humanizer #28. Computed twin: `lex_phrase`.

#### `negpar`: no "not X but Y"
*"The text has no 'not X, but Y' or 'it's not just X, it's Y' construction."* Source: stop-slop, humanizer #9. Computed twin: `negpar_rx`.

#### `padding`: no padding
*"Every sentence in the text adds information."* Source: humanizer #23 (filler).

#### `participle`: no tacked-on -ing clause
*"No sentence in the text ends with a tacked-on phrase that adds shallow commentary, such as ', highlighting its importance' or ', ensuring a seamless experience'."* Source: humanizer #3 (superficial -ing analyses), marketingskills "trailing pile-on".

#### `pep`: no pep-talk tone
*"The tone of the text is calm and matter-of-fact, not excited."* Source: anti-ai-slop.

#### `plain`: plain words
*"The text uses plain words instead of formal ones."* Source: humanize specificity.

This is the only **Score** parameter. Jev is asked "How plain are the words in `text`?" and picks one of three levels, worst first: *Mostly formal or business words (utilize, facilitate, regarding)*, *A mix of plain and formal words*, *Plain everyday words throughout*. The result is normalised to 0 to 1.

Threshold 0.50. In the one run documented in [the worked example](worked-example-and-tuning.md#worked-example) it was the only required parameter that failed: it scored 0.07 on the input and 0.40 on the result, and no candidate in that run got above 0.41. The default tolerance of 1 let it through.

#### `puffery`: no puffery
*"The text uses no superlatives such as ultimate, game-changing or world-class, and calls nothing a testament, a milestone or pivotal."* Source: humanizer #1 and #4 (significance inflation, promotional tone).

#### `stock`: no stock AI vocabulary
*"The text uses none of the stock AI vocabulary such as seamless, leverage, unlock, streamline, robust, delve, tapestry or landscape."* Source: anti-ai-slop banned words, humanizer #7. Computed twin: `lex_stock` (full word list in [lexical.md](computed-parameters.md#lexical-parameters-computed)).

#### `throat`: no throat-clearing
*"The first sentence of the text already carries content, not a warm-up."* Source: stop-slop, humanizer #28.

### The 2 advisory parameters

#### `vague`: no vague declaratives
*"The text names concrete things and avoids generic statements about importance, impact or the future."* Source: stop-slop #4, humanizer #25. Scored and shown, never blocking.

#### `voice`: a person's voice
*"The text sounds written by a person, not generated by AI."* Source: humanizer personality. The weakest separator of the set (AUC 0.917), and plain human text averages only 0.514 on it.

### Screened out

Candidates that did not make the battery, with the recorded reason (`battery_deslop.json`, `meta.decisions`):

| candidate | reason dropped |
|---|---|
| `active` (active voice) | AUC 0.761: too weak a separator |
| `rhythm` (varied sentence length) | Its sentence-length question scored hand-written sloppy texts *above* plain ones (AUC 0.15 on them): the wrong direction |
| `oneidea` (one idea per sentence) | Plain text scored only 0.47 on it, so it could not guide an edit. The computed length, comma and conjunction rules cover run-ons |
