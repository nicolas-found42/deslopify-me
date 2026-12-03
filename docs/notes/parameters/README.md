# Scoring parameters

Every candidate text is graded on **31 mandatory parameters** (rubric 3.3, battery schema 3). Each was kept because it separates AI-style prose from human prose; [parameter-selection.md](../parameter-selection.md) has the evidence and the 27 removed in 3.1. A text passes only when every parameter clears its own floor, the preservation audit passes, and the assembled document passes final verification. A mean never authorizes acceptance.

The [bundled policy](../../../rust/battery/bundled.json) contains the definitions. [`deslop-make-battery`](../../reference/tools.md#deslop-make-battery) builds the battery, and the [battery module](../../../rust/battery.rs) validates and hashes it. The site check compares the documented questions and floors with the battery.

## How a parameter is asked

Each judged or located parameter asks **one affirmative question: is this specific defect present?** Its `criteria.true` describes the defect and `criteria.false` what does not count as one. Jev returns P(defect) and the parameter's score is **1 − P(defect)**, so a high score is still good and every floor is still "score ≥ floor". The raw probability is kept in each record (`normalization.polarity = defect_present`).

Two parameters keep the acceptable outcome as `true`: the `faithful` preservation gate (its score is the weakest answer of the per-passage meaning audit, with the audit's 0.55 floor) and the `plain` 3-level Score, whose acceptance is the probability mass on its acceptable levels.

`JevScorer(framing="clean")` asks the inverted question ("Is the text free of this defect?") without inverting the score. It exists only to compare the two framings on labelled data; production runs use `framing="defect"`.

## Kinds

| kind | what happens | count |
|---|---|---|
| located, every occurrence | A pattern in `spec.findings()` locates candidates. Jev gets the parameter's question **and** one question per located occurrence (at most `OCCURRENCE_CAP = 6` per parameter per unit). The score is the minimum, so one real defect cannot be averaged away. | 11 |
| located, rate over the text | The candidates are passed as evidence for **one** frequency judgment over the whole text; no per-occurrence questions. Used for density defects (`opener_repetition`, `bold_emphasis`, `transition_overuse`, `enumeration_scaffold`). | 4 |
| judged | Jev answers the question about the text with no locator. | 14 |
| 3-level Score | `plain` only. | 1 |
| preservation gate | `faithful`: the bidirectional per-passage meaning audit in [the preservation module](../../../rust/preservation.rs). | 1 |

Located candidates are possible defects, not verdicts. A match with a technical sense, an allowed term (`--allow`), a citation or protected text is acceptable when Jev says so.

## What the judge sees

Standalone style questions are asked about the rewrite alone: the original is **not** in their state. With the original present, Jev partly judged the original instead of the text (the same rewrite scored `throat` 0.37–0.48 with it and 0.96–0.97 without). Source-relative parameters are asked in a second request that includes the original:

- the five that ask whether the rewrite *added* formatting the original did not have (`bold_leadin`, `bold_emphasis`, `heading_style`, `format_mismatch`, `list_overuse`);
- `generic_content`, which since rubric 3.2 asks whether the rewrite is *more generic* than its source;
- `positive_skew`, whose acceptable case includes a wholly positive source.

A faithful rewrite cannot make a generic source specific without inventing detail or deleting claims. Asked about the text alone, `generic_content` failed every faithful rewrite of the config docs description (0.37–0.46 against 0.61). Asked against the source, it separates faithful rewrites (0.78–0.99) from rewrites that turned a detail generic or added a generic sentence (0.03–0.06). It has no corpus floor (the corpus has no rewrites), so it uses TypeSafe's 0.70 line.

`positive_skew` is a property of the whole document, so a unit is judged inside its document: the other units at their current source text, in the state's `context.document`. `paragraph_uniformity` gets the document for the same reason: a unit is one paragraph, so alone it read 0.99 while the document read 0.71–0.73; with the document it reads 0.73–0.78. Only these two questions get the document. The config docs description unit is wholly positive, but its caveat sits in another unit. Alone it scored 0.27–0.35; with its document, 0.89.

`heading_style` is not asked when the rewrite's headings are exactly the source's: the checks already forbid changing them, so it passes in code (`battery.CODE_DECIDABLE`).

Span diagnosis never sees the original.

## What writers see

For each failing parameter the writer prompt lists the score, the label, the defect and the parameter's `fix` line. Parameters passing by less than `FRAGILE_MARGIN = 0.05` are listed as fragile ("do not introduce: …"). Located candidates are listed with exact offsets, capped like the questions.

## Near-floor re-check

A reading within `RECHECK_BAND = 0.05` of its floor, on either side, or a Score answer with confidence below `LOW_CONFIDENCE = 0.5`, is not trusted alone. The engine asks again (with the question order shuffled): two readings on the same side of the floor settle at the lower one; a split gets a third reading and the median of three decides (see the [search implementation](../../../rust/engine/search.rs)).

- **Before acceptance**, every near-floor parameter of a passing best is re-checked. Parameters with more margin are not re-asked.
- **During the search**, a try whose remaining failures are *all* inside the band has those failures re-checked, so one noisy reading cannot block an otherwise passing try. Tries with any clear failure are not re-checked.
- The final verification of the assembled document is one fresh complete assessment, and its near-floor readings get the same re-check. Document-level properties such as `paragraph_uniformity` are first seen there: a unit is one paragraph, so the search cannot see them. The config docs failed once at 0.66, then read 0.74, 0.73 and 0.69 against its 0.70 floor. A final reading that fails a parameter every unit passed during the search is re-checked however far below the floor it is: the review read `positive_skew` 0.75–0.83 ten times in the search, then 0.56 once in the final check. When every unit's text passed its own full meaning audit, the document audit asks only what no unit audit covers: relationships across passages, the document's scope and citations (`preservation.DOCUMENT_ONLY`). Re-asking each passage question over the whole document contradicted the unit verdicts. In the long memo, the unit audit accepted the sign-off 3 of 3 times, and the same passage scored 0.26–0.46 in the 41-question document audit.

## Changes in rubric 3.0 (from 2.0)

- **Merged twins.** `lex_stock` + `stock` → `stock` (located by the stock lexicon). `negpar_rx` + `negpar` → `negpar` (located by the contrast pattern). `lex_phrase` is retired: its pattern was split into locators for `chatbot`, `meta`, `section_summary`, `cliche`, `urgency_frame` and `reader_address`.
- **31 new parameters** cover durable tells the old battery missed: copula substitutes, padded triplets, bold lead-ins and emphasis, Title Case headings, false ranges, padding transitions, mid-text recaps, AI disclaimers, template residue, setup-and-reveal, self-answered questions, challenges-and-prospects formulas, false balance, nominalizations, passive voice that hides the actor, abstractions as actors, synonym cycling, repeated openers, templated paragraphs, over-explanation, doublets, cliches, paragraph wrap-ups, stacked asides, enumeration scaffolding, scripted reader address, certainty boosters, manufactured urgency, list overuse and format mismatch.
- Every judged question is affirmative and single-property, with explicit "not a defect" criteria, including profile exemptions (for example, passive voice in academic methods sections).
- Floors: see [parameter-selection.md](../parameter-selection.md#floors). They are corpus proxy floors, not validated calibration; [calibration.md](../calibration.md) says what validation requires.

Old run reports that name `lex_stock`, `lex_phrase` or `negpar_rx` were produced under rubric 2.0; their scores are not comparable with 3.0 scores.

## All 31

The questions, floors and fixes of all 31 parameters are in the docs site's [Reference: parameters](../../reference/parameters.md), which the site checks keep in step with the bundled policy.

## Older documents in this folder

`computed-parameters.md`, `judged-parameters.md`, and `worked-example-and-tuning.md` describe an earlier, pre-mandatory version of the scorer (28 parameters, `tolerance`, `--target-grade` success exits, count-based computed scores). They are kept as a historical record of why the design changed and do not describe current behaviour.
