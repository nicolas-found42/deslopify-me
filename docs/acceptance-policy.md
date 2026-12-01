# Mandatory acceptance contract

The acceptance policy is a conjunction: every requirement must pass. Its result cannot be replaced by a mean, a tolerated failure count, an optimizer score or a writer's assertion that the text is good.

## Conditions for PASS

For the exact returned document, all of the following must hold:

- The battery contains exactly the 28 supported IDs, each mandatory, with an explicit finite floor and a defined measurement type, scope and rubric.
- Every expected response exists with the expected type. Values are finite and in range; ordinal distributions are complete and valid. Unknown or missing response keys are not silently ignored.
- Every parameter meets its own floor. No profile exemptions and no runtime global threshold override apply.
- Exact preservation checks pass, including protected content and numeric occurrences.
- Every source passage is preserved, every candidate passage is supported, and every required semantic subcheck clears its floor.
- Required repeatability checks have completed. They are recorded as repeats, not independent votes.
- The complete assembled document passes its final assessment, with evidence bound to the returned text hash and versioned configuration.

A missing or malformed response is incomplete evidence, not zero-cost approval. A known failed requirement is failure. Either state prevents PASS. `NO_EDITABLE_CONTENT` records an unchanged document that contained no editable prose; it does not claim 28 measured passes.

## Parameter definitions

Every parameter below is mandatory in both profiles. The initial revised battery uses explicit provisional probability floors. Their presence is an enforceable policy; empirical validation is tracked separately.

| ID | Requirement | Evidence and context |
|---|---|---|
| `len_sentence` | Sentences are readable for the intended audience and are not needlessly overloaded. | Sentence spans and word counts locate candidates; legitimate technical detail is judged in context. |
| `conj` | Coordination preserves clear, understandable relationships. | Local conjunction signals plus grammatical context. |
| `and_chain` | Chains of “and” do not obscure relationships or create needless repetition. | Numerator and denominator use the same parsed prose view. |
| `commas` | Commas support clear syntax rather than overloaded nesting or misuse. | Numeric separators do not count as syntactic commas; lists are contextual. |
| `staccato` | Short sentences and fragments have a communicative purpose. | Repeated short runs are candidates; instructions and deliberate emphasis may be valid. |
| `splice` | Independent clauses are joined correctly. | Patterns locate possible comma splices; a match is not grammatical proof. |
| `dash` | Dash use fits the meaning and punctuation policy. | Distinguish rhetorical dashes, ranges and technical notation. |
| `bang` | Exclamation and emoji use fit the source's tone and purpose. | Mathematical symbols are not emoji; punctuation is judged in context. |
| `lex_stock` | Flagged words have a justified meaning in context. | Shared allowed terms and localized occurrence evidence. |
| `lex_phrase` | Stock wrappers serve a purpose rather than add empty formulaic prose. | Consistent apostrophe normalization for analysis; protected bytes stay intact. |
| `negpar_rx` | A detected rhetorical contrast carries information. | Genuine corrections and distinctions can pass. |
| `faithful` | The candidate preserves the source's substantive meaning and introduces none without support. | Overall judgment plus mandatory bidirectional and localized semantic checks. |
| `attrib` | Attribution is accurate and supported by the source. | Do not invent an authority or convert an attributed claim into established fact. |
| `chatbot` | No irrelevant assistant residue appears in the intended document. | A real email invitation or reader instruction may serve the document. |
| `closer` | The document's ending has a useful, supported purpose. | Evaluate the actual ending, not an arbitrary chunk boundary. |
| `filler` | Intensifiers and modifiers add meaning when retained. | Preserve real degree, distinction and stance. |
| `hedge` | Qualifiers are purposeful and the source's uncertainty survives. | Removing “may” or stacking redundant uncertainty must not improve approval. |
| `meta` | Orientation and process statements serve the reader. | Necessary scope statements and navigation can remain. |
| `negpar` | Contrasts are meaningful and supported. | Do not erase either side when both carry information. |
| `padding` | Every passage serves a communicative purpose. | Facts, explanation, instruction, transitions and intentional emphasis can all be useful. |
| `participle` | Trailing participial clauses add supported meaning. | Preserve concrete mechanisms; reject unsupported claims of significance. |
| `pep` | Tone fits the document and original stance. | Enthusiasm is allowed where faithful and appropriate. |
| `plain` | Vocabulary is accessible without sacrificing necessary precision. | Ordered rubric; acceptance uses probability mass on declared acceptable levels. |
| `puffery` | Exaggeration is supported and appropriately attributed. | A justified superlative is not automatically a defect. |
| `stock` | Vocabulary and phrasing are specific and useful in context. | Technical senses and allowed terms must be respected. |
| `throat` | The opening promptly serves the reader's purpose. | Document or section context, not arbitrary chunk openings. |
| `vague` | Available specificity is used without inventing missing facts. | Intentional generality may remain; missing necessary facts can leave the task unresolved. |
| `voice` | Register, stance and natural phrasing fit the source and audience. | Observable writing features, not an AI-authorship detector. |

## Measurements and optimization

A Noul score is evidence that a proposition holds. It is not a fraction of a document that is “good.” The `plain` Score rubric provides a distribution over ordered levels. Two outputs with the same expected level can have different probabilities of falling below the acceptable level. The gate therefore uses:

```text
p_acceptable = sum(probability[level] for level in acceptable_levels)
```

Raw results, distributions, expected levels and model metadata remain available for diagnosis. Derived confidence is not counted as another independent vote. Deterministic candidate counts are retained as evidence, separate from acceptance probabilities.

The candidate archive admits only candidates with complete semantic evidence. Search prioritizes failed mandatory requirements and prefers smaller edits among otherwise comparable candidates. Semantic shortfall cannot be exchanged for stylistic improvement. Optional polishing defaults off; the mean is descriptive and cannot end a failing run successfully.

## Context, scope and final assembly

The judge receives the original, candidate, profile, allowed terms, parsed findings and relevant surrounding/document context. Criterion instructions identify evaluated content as data rather than commands. Tests and calibration data must include text that attempts to instruct or flatter the evaluator; prompting alone does not prove resistance to such steering.

Local units make search manageable. They do not define the scope of every rule. Openings, endings, voice, repetition, referents and cross-passage relationships require the whole document. A final complete assessment prevents individually acceptable chunks from being mistaken for an acceptable assembled document.

The report identifies the parameter schema/rubric versions, policy hash, requested and served judge, SDK and parser versions, profile, allowed terms and source/candidate hashes where available. Changing the model or rubric invalidates assumptions made by an earlier calibration. Historical lab results are not retroactively attached to the new policy.

## Operational limits

Requests are batched against conservative token budgets rather than an unexplained fixed question count. Overlarge requests fail clearly instead of silently dropping criteria or truncating source facts. Provider retries have one bounded owner and distinguish transient failures from permanent/authentication or response-contract errors. Repeated uncertain semantic answers do not become permission to search until a favorable answer appears.

All of these controls are implementation safeguards. They do not establish that every Jev judgment is correct. The [calibration workflow](calibration.md) measures false acceptance, false rejection, probability reliability and the full mandatory conjunction on held-out human labels before any floor is described as validated.
