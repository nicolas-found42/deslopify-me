# Which parameters measure slop

Rubric 3.1 keeps a parameter only if it separates AI-style prose from human prose. This page records the measurements, the selection rule, the 27 parameters removed, the 2 added, and how the floors were set. The corpus floor command applies the same calculation to scores saved with a current provenance manifest. [Evaluation data](evaluation-data.md) · [Corpus floor command](../reference/tools.md#deslop-corpus-floors) · [Related work](external-resources.md)

## Why

Rubric 3.0 had 56 mandatory parameters at a 0.80 floor. Scored on 7,152 human passages (MAGE, 150–250 words, 8 genres) and 609 instruction-model outputs (Beemo), **0 of 7,152 human passages passed all of them at any floor from 0.50 to 0.80**, and many parameters failed human text more often than AI text. A mandatory gate that rejects human writing more than AI writing does not measure slop. It forces edits to clean text, and that is what the writers then fail at.

## Two corpora, two answers

| Corpus | Human | AI | What separated |
|---|---|---|---|
| Older instruction models: Beemo outputs (Zephyr, Llama, Mixtral, …) vs MAGE human passages | 7,152 | 609 | About a dozen judged parameters, led by `paragraph_uniformity` (AUC 0.89) and `voice` (0.78) |
| Prompt-matched current models: Claude Haiku 5.5, GPT-5.6, Gemini 4, DeepSeek 4.1 answering the same Beemo prompts as the human answers | 160 | 464 | **No judged parameter.** Jev rated the current models' prose cleaner than the human answers on 50 of 55. Only computed statistics separated: higher lexical diversity (AUC 0.75), fewer contractions (0.69), more markdown (0.64) and colons (0.62) in AI text. |

AUC is P(a human text scores cleaner than an AI text). 0.5 means no separation; below 0.5 means the parameter flags human text more.

**Decision (the project owner's call, 2026-12-01):** the battery targets **slop tells**: the defects that appear in older or cheaper model output and in sloppy AI prose generally, kept only where they do not fire on human text. Clean output from current models then passes, which is the right outcome for a de-slop tool. Statistical "sounds like AI" features (contractions, lexical diversity) are humanizer or detector-evasion targets and were not added.

## Selection rule (fixed before applying it)

On the older-model corpus (7,152 human, 609 AI):

- **Remove** a parameter if AUC < 0.50, or if AUC < 0.55 while more than 5% of human passages fail at 0.70.
- **Exception: keep** a rare, unambiguous tell whose human false-reject rate at 0.70 is ≤ 2% (it costs nothing on human text).
- **Add** a candidate only if AUC ≥ 0.60 and ≤ 10% of human passages fail it at 0.70.

### Removed (27)

| Parameter | AUC | Human fail @0.70 | Note |
|---|---|---|---|
| `len_sentence` | 0.21 | 95.5% | Human prose has long sentences. |
| `commas` | 0.25 | 21.6% | |
| `conj` | 0.28 | 18.1% | |
| `splice` | 0.30 | 61.1% | Casual human prose splices. |
| `parenthetical` | 0.30 | 6.4% | Humans use more asides. |
| `passive` | 0.31 | 42.3% | AI uses *less* passive (Reinhart et al., PNAS 2025). |
| `dash` | 0.35 | 7.6% | Em dashes are no longer a reliable tell. |
| `hedge` | 0.35 | 17.7% | |
| `negpar` | 0.35 | 10.2% | Human writers use "not X, but Y" too. It was the best judged parameter on current models (0.56), so it is the first to revisit. |
| `attrib` | 0.36 | 9.9% | Attribution changes are still caught by the meaning audit. |
| `certainty_boost` | 0.36 | 6.0% | |
| `false_range` | 0.40 | 6.7% | |
| `filler` | 0.40 | 26.5% | |
| `over_explanation` | 0.42 | 29.8% | |
| `staccato` | 0.42 | 14.8% | |
| `synonym_cycling` | 0.43 | 5.8% | |
| `doublets` | 0.44 | 5.9% | |
| `nominalization` | 0.44 | 7.2% | |
| `setup_reveal` | 0.44 | 6.9% | |
| `rhetorical_question` | 0.47 | 18.4% | |
| `and_chain` | 0.48 | 25.5% | |
| `vague` | 0.51 | 39.7% | Source-relative; invented specifics are still caught by the meaning audit. |
| `abstract_agency` | 0.52 | 18.5% | |
| `placeholder` | 0.52 | 8.4% | |
| `cliche` | 0.53 | 20.8% | |
| `bang` | 0.54 | 5.1% | |
| `padding` | 0.53 | 56.7% | |


Meaning safety does not depend on the removed parameters. The per-passage meaning audit keeps its condition, modality, attribution, quantity and support questions, and the `faithful` gate is unchanged.

### Kept (29, including `faithful`)

- **AUC ≥ 0.55 (20):** `paragraph_uniformity` 0.89, `voice` 0.78, `heading_style` 0.69, `closer` 0.67, `ai_disclosure` 0.66, `chatbot` 0.66, `pep` 0.65, `participle` 0.64, `section_summary` 0.64, `throat` 0.64, `opener_repetition` 0.63, `format_mismatch` 0.62, `paragraph_wrapup` 0.62, `stock` 0.62, `bold_leadin` 0.57, `challenges_formula` 0.57, `meta` 0.57, `puffery` 0.57, `reader_address` 0.55, `urgency_frame` 0.55.
- **AUC 0.50–0.55 with ≤ 5% human fails (3):** `rule_of_three`, `list_overuse`, `enumeration_scaffold`.
- **Rare-tell exception (5):** `bold_emphasis`, `both_sides`, `copula_avoid`, `transition_overuse`, `plain`.
- **Gate:** `faithful`.

### Added (2)

Twelve research-based candidate questions were scored on 743 human and 715 older-model AI passages:

| Candidate | AUC | Human fail @0.70 | Outcome |
|---|---|---|---|
| `positive_skew` (only positives, no cost or caveat) | 0.69 | 4.0% | **Added** |
| `generic_content` (sentences that would fit any topic) | 0.62 | 8.3% | **Added** |
| `uniform_sentences` | 0.72 | 36.3% | Rejected: fails too much human text. |
| `no_personal_texture` | 0.65 | 35.0% | Rejected: fails too much human text. |
| `paired_coordination` | 0.62 | 24.4% | Rejected: fails too much human text. |
| `summary_close` | 0.61 | 31.0% | Rejected: fails too much human text. |
| `listy_structure` | 0.58 | 5.9% | Rejected: AUC below 0.60. |
| `importance_flag`, `evaluative_adjectives`, `tradeoff_free`, `explaining_the_obvious`, `mannered_prose` | 0.43–0.53 | — | Rejected: no separation. |

## Floors

The bundled `proxy_floors.json` records the historical rubric-3.1 study of 7,152 human and 609 AI texts. Each floor carries its parameter's definition hash. The battery builder applies a floor when the definition matches. Each floor is the second percentile of the parameter's human scores on half A, split by content hash, kept within **0.30–0.70**. The numbers below are measured on half B. The corpus study omits the per-passage meaning audit, which uses 0.55.

**Held-out result:** 62.7% of human passages pass all 30 judged parameters (rubric 3.0 at 0.80: 0%), against 20.0% of older-model AI outputs. 15.8% of Beemo's expert edits pass, slightly below the AI originals; that has not been investigated.

| Parameter | Floor | AUC | Human fails (held-out) | AI flagged (held-out) |
|---|---|---|---|---|
| `paragraph_uniformity` | 0.70 | 0.89 | 1.1% | 38.0% |
| `voice` | 0.30 (lower limit) | 0.78 | 3.8% | 4.4% |
| `positive_skew` | 0.68 | 0.71 | 1.7% | 7.8% |
| `ai_disclosure` | 0.70 | 0.69 | 0.1% | 0.0% |
| `closer` | 0.30 (lower limit) | 0.67 | 4.7% | 26.1% |
| `heading_style` | 0.68 | 0.67 | 2.0% | 15.9% |
| `chatbot` | 0.30 (lower limit) | 0.65 | 4.4% | 6.4% |
| `throat` | 0.42 | 0.65 | 1.5% | 18.6% |
| `pep` | 0.55 | 0.64 | 1.5% | 2.7% |
| `generic_content` | 0.61 | 0.64 | 2.2% | 13.9% |
| `section_summary` | 0.55 | 0.64 | 2.1% | 9.5% |
| `format_mismatch` | 0.70 | 0.63 | 0.2% | 1.0% |
| `paragraph_wrapup` | 0.36 | 0.62 | 2.4% | 9.5% |
| `stock` | 0.30 (lower limit) | 0.61 | 1.6% | 9.2% |
| `opener_repetition` | 0.30 (lower limit) | 0.60 | 9.3% | 8.1% |
| `participle` | 0.70 | 0.59 | 1.4% | 7.1% |
| `bold_leadin` | 0.70 | 0.59 | 0.0% | 0.3% |
| `challenges_formula` | 0.70 | 0.58 | 1.4% | 9.8% |
| `meta` | 0.30 | 0.57 | 2.0% | 4.1% |
| `puffery` | 0.30 (lower limit) | 0.57 | 2.3% | 12.2% |
| `list_overuse` | 0.70 | 0.56 | 0.6% | 0.3% |
| `urgency_frame` | 0.70 | 0.55 | 1.8% | 1.7% |
| `reader_address` | 0.53 | 0.54 | 2.3% | 1.4% |
| `enumeration_scaffold` | 0.61 | 0.53 | 1.8% | 1.0% |
| `rule_of_three` | 0.70 | 0.52 | 2.0% | 5.4% |
| `transition_overuse` | 0.70 | 0.50 | 0.2% | 0.3% |
| `plain` | 0.64 | 0.45 | 1.8% | 6.4% |
| `copula_avoid` | 0.70 | 0.45 | 1.6% | 2.7% |
| `bold_emphasis` | 0.70 | 0.44 | 0.1% | 0.7% |
| `both_sides` | 0.70 | 0.37 | 0.3% | 0.7% |

`section_summary` was re-measured on 2026-12-03 after its question was reworded to cover a summary label with nothing before it to summarize. The same 8,370-passage pool was used, and only that row was adopted. The previous wording measured 0.44, 0.59, 2.0% and 5.4%.

"(lower limit)" marks parameters whose human 2nd percentile is below 0.30: they still separate AI from human text, but are noisy on human text, so they fail only when Jev is at least 70% sure.

## Second diagnosis round (2026-12-01)

After rubric 3.1, five held-out texts still failed. A writer loop that records every audit and `faithful` answer found these causes. Each fix was checked with a historical live meaning probe: 17 cases × 2 repeats, 0 wrong.

| Cause | Evidence | Fix |
|---|---|---|
| A separate whole-document `faithful` question ran after the audit and compounded small allowed edits. | It rejected 14 of 15 audit-accepted tries (bullet notes 0.30–0.54) and never caught a change the audit missed. | `faithful` is the audit's weakest answer, with the audit's 0.55 floor. |
| The original in the style-scoring state leaked into judgments of the rewrite. | The same rewrite scored `throat` 0.37–0.48 with the original present, 0.96–0.97 without; `chatbot` 0.44 vs 0.97; `meta` 0.39 vs 0.90. | Standalone style questions see only the rewrite; 5 source-relative ones get a second request with the original. |
| Assistant framing ("Here's a quick summary of what I found") was not listed as filler, so "found" triggered an attribution question. | `attribution_2` 0.29 on every try. | Added to the stock-phrase lexicon, plus an allowance for acknowledgements and announcements. |
| "I'm thrilled to **say** that" put "say" outside the filler span. | `attribution_4` 0.38–0.53. | Lexicon covers "thrilled/excited/pleased to say/share/announce (that)". |
| Meaning rules treated every dropped evaluation as an omission, so promotional adjectives on a factual description ("a seamless, robust way to load files") could not be removed without failing. | Config docs `preserved_0` 0.18–0.33. | Allowance for promotional adjectives on a factual description; a verdict, recommendation, ranking or comparison that is the point must stay. `document_scope` shares the allowance. |

Still open after this round: the config docs' first passage scores 0.35–0.49 for edits that also turn "**ensure** fast reads" into "for fast reads", which loses a guarantee and is genuinely borderline. Several long-memo tries make real errors that the audit correctly rejects: changing "pivotal" to "strong", narrowing "any questions" to "questions about Q3", and inventing a new closing line.

## Third diagnosis round: config docs and long memo (rubric 3.2)

Once the run records showed which runs were valid, two held-out texts still failed with working writers. Every cause below was reproduced live before it was fixed.

| Cause | Evidence | Fix |
|---|---|---|
| `positive_skew` judged one unit alone, and the config docs caveat sits in another unit. | The description unit cannot pass without an invented drawback: 0.27–0.35 alone, 0.89 with its document. | `positive_skew` sees the unit's document and the source. |
| `generic_content` asked whether the text is generic, so a faithful rewrite of a generic source could not pass. | Faithful rewrites of the config docs description scored 0.37–0.46 (floor 0.61), and 0.47–0.52 for the whole document. Climate's last failure was the same. | Source-relative (project owner's decision, 2026-12-01): the defect is a rewrite more generic than its source. Probe: faithful rewrites 0.78–0.99, more generic ones 0.03–0.06. Floor 0.70, as it has no corpus evidence. |
| The writers' `stock` fix line gave "a seamless, robust way to load files" -> "loads files" as its example. Next to a sentence about ease of use, the judge reads those adjectives as claims. | Dropping them scored 0.25–0.35 in the unit, 0.73 for the sentence alone; "a simple, reliable way" scored 0.67–0.73 and passes the style floors. 9 of 10 audited tries in a live round failed this passage. | Fix lines restate the property in a plain word; dropping is only for when nothing else relies on it. |
| "Simply call X and you're good to go!" -> "Call X." loses "nothing else is needed". | 0.43–0.53; "Call X; no other setup is needed." 0.64–0.68, passing every style floor. | The `pep` fix line says to state such a phrase plainly. |
| The whole-document audit re-asked every passage question already settled per unit, and answered noisier. | Long memo: the unit audit accepted the sign-off unit 3 of 3 times. In the 41-question document audit the same passage scored 0.26–0.46, and "Best, Dana", kept verbatim, 0.50. The document-only questions scored 0.91–0.96. | When every unit passed its own full audit, the document audit asks only `document_*` and `citation_*`. |
| Style questions compared a text with protected spans blanked out against the raw original. | The unchanged config docs input scored `generic_content` 0.13: the judge saw `ConfigLoader` "removed". | The original and the document get the same view as the text. This also affects the five formatting questions. |
| One reading just under the audit floor rejected a correct edit, and the rejected text then counted as tried. | The long memo's sign-off rewrite failed `condition_0` at 0.53 with its condition intact; 42 later tries returned the same text as duplicates. | Audit rejections resting only on answers within 0.05 of the floor get the style re-check (median of three on a split). In the next loop this rescued 4 correct edits. |
| The unit-level names check rejected dropping "Q3" from the memo's sign-off, although the plan above it names Q3. | 10 of 20 sign-off tries were stopped by the content gates. | A unit may drop a name the rest of the document keeps; the assembled document is still checked against the whole source. |
| The final document check had no near-floor re-check. | `paragraph_uniformity` is first seen there (a unit is one paragraph). Config docs failed at 0.66, then read 0.74, 0.73 and 0.69 against 0.70. | Near-floor readings of the final document are re-checked too. |
| The condition, modality and attribution questions were not given the filler list that the passage question uses. | Long memo sign-off: dropping "don't hesitate to" read as a changed condition, 0.46–0.56 with the condition intact (0.51 twice after the re-check). Removing the condition itself scored 0.10–0.14. | Those questions share the filler definition: 0.91–0.93 for the intact condition, 0.31–0.36 with it dropped; live probe 0 wrong of 34. |
| Repeated replies were never reported back to the writers. | 61 of 82 replies were duplicates in a memo loop. | A duplicate is added to the prompt's "recent attempts" list: 50 of 78 in the next loop. Still the main waste. |

Floors are now bound per parameter (`battery.param_hash`), so changing `generic_content` kept every other corpus floor.

Live loops after these fixes (OpenCode Go, 5 copies of `deepseek-v4.1-flash`): config docs passed final verification in 1 of 2 four-round loops; the other failed on the final `paragraph_uniformity` reading this re-check now covers. The long memo reached a unit candidate passing all 31; its near-floor re-check then failed `participle` at 0.63–0.67.

### Margin and duplicates (after round 3)

Three benchmark runs on nearly the same code passed 5, 4 and 3 of 8. Every failure in the last run was a near-floor reading that the final re-check confirmed. A unit stopped searching as soon as it cleared every floor, so a fresh reading of the final document could land on the other side.

- **Margin:** among passing texts the objective prefers fewer parameters within 0.05 of their floor. An edited unit that passes with such parameters keeps searching for up to `margin_rounds` (2) rounds without a new best. Its writers are asked to move those parameters clearly past their line. A text that passed untouched is still left alone, and a limit that cuts the margin search short still sends a passing text to final verification.
- **`paragraph_uniformity` sees the document**, like `positive_skew`: a unit is one paragraph (0.99 alone; the document read 0.71–0.73; the unit with its document 0.73–0.78).
- **Duplicates are a symptom, not a cause.** Writers return the same text from different prompts: climate gave 10 distinct replies to 40 calls. Temperature reaches the provider (one identical prompt gave 4 replies in 5 calls). Two countermeasures were measured and removed because neither changed the repeat rate: listing the edits already tried on a parent (65% → 72% repeats) and giving each contrast try its own target (72%). The replies converge because the remaining failures need an edit the meaning audit forbids. In climate, every faithful rewrite fails `closer` (0.03–0.05), and dropping the closing claim fails the audit (0.13).

### Generic closing lines (project owner's decision, 2026-12-02)

A generic aspirational closing line ("By working together, we can unlock a sustainable future for generations to come") may now be dropped, like the upbeat sign-off the audit already allowed. Adding that permission to the criteria did not work: the dropped essay closer still read 0.20, with 0.22 on the possibility question. So the audit now asks a separate judgment about the source's last passage (`closing_i`): is it generic aspiration that adds no specific fact, request, commitment or warning? When Jev answers yes with P ≥ 0.70, code waives that passage's checks (`Audit.checked`). The writers' `closer` fix line says the same. Live probe, two new cases: the essay with its closer dropped is accepted; a notice whose closing commitment ("From April 2, all loans will be handled at the new building") is dropped is still rejected (`closing_2` 0.00). Result: 0 wrong of 38.

### Bullets and long memo (rubric 3.3, 2026-12-02)

| Cause | Evidence | Fix |
|---|---|---|
| Round 3 gave the original the same blanked view as the text. That view blanks headings, list markers and bold, so the formatting questions could no longer see that the original already had the bold labels. | The unchanged bullets source failed `bold_leadin` (0.38). | The five formatting questions see both texts in `spec.format_view` (markup kept); every other question keeps the blanked view. |
| `paragraph_uniformity` read three bullets as three templated paragraphs. List markers were blanked, and the structure check keeps the number of items. | Writers' output 0.31–0.35 (0.52–0.60 with markup) against 0.70. | Project owner's decision: it sees markup, and list items are not paragraphs. Bullets 0.77–0.89, templated prose still 0.02, climate and memo unchanged (0.98, 0.82). |
| `positive_skew` was absolute, and a celebratory update has no downside to keep. | The unchanged bullets source read 0.60 against 0.68. | Project owner's decision: source-relative, so the defect is a rewrite more one-sided than its source. Unchanged positive source 0.97; drawbacks kept 0.89–0.90; drawbacks dropped or softened 0.01. |
| Source-relative `generic_content` counted an allowed deletion as genericness. | The memo sign-off without "Let's make Q3 our best quarter yet!" read 0.55 (the dropped sentence named Q3). | Omissions are left to the meaning audit. Same sign-off 0.77–0.82; probe 10 of 10 right; made-generic rewrites still 0.04–0.08. |

`heading_style` is decided in code (project owner's decision): when the rewrite's headings are exactly the source's, it passes without a question (`battery.CODE_DECIDABLE`). Original headings are protected and the structure check rejects added or removed headings, so the judge had nothing of the rewrite to judge. It scored the source's own heading instead: config docs 0.54 as is, 0.53 with a heading added. That failed config docs' final check at 0.52–0.54. A changed heading is still judged.

Floors: `positive_skew` and `paragraph_uniformity` use 0.70 now that their definitions changed (`paragraph_uniformity`'s corpus floor was already 0.70); every other corpus floor is kept.

## Limits

- "Human" is a strong prior, not a label. MAGE's human domains include casual Yelp and Reddit prose, which contains real comma splices and long sentences; a copy-editing tool would want some of the removed checks.
- The AI side of the main corpus is older instruction models. Tells rotate by model generation (Graphite 2026; Wikipedia's "historical indicators"), so this selection should be re-run as models change: score a new corpus with `deslop-corpus-floors score` and repeat the analysis.
- Floors are proxy-calibrated, not validated. `calibration_status` stays `pending` until human-labelled, per-parameter evidence exists ([calibration.md](calibration.md)).
