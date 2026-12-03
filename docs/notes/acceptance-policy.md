# Mandatory acceptance contract

The acceptance policy is a conjunction: every requirement must pass. Its result cannot be replaced by a mean, a tolerated failure count, an optimizer score or a writer's assertion that the text is good.

## Conditions for PASS

For the exact returned document, all of the following must hold:

- The battery contains exactly the 31 supported IDs, each mandatory, with an explicit finite floor and a defined measurement type, scope and rubric.
- Every expected response exists with the expected type. Values are finite and in range; ordinal distributions are complete and valid. Unknown or missing response keys are not silently ignored.
- Every parameter meets its own floor. No profile exemptions and no runtime global threshold override apply.
- Exact preservation checks pass, including protected content and numeric occurrences.
- Every source passage is preserved, every candidate passage is supported, and every required semantic subcheck clears its floor.
- Near-floor re-checks have completed. Every judged parameter within 0.05 of its floor, and every Score answered with confidence below 0.5, is asked again; two readings that agree settle at the lower one, and a split is decided by the median of three. They are recorded as repeats, not independent votes, and a reading is never retried until it is favorable.
- The complete assembled document passes its final assessment, with evidence bound to the returned text hash and versioned configuration.

A missing or malformed response is incomplete evidence, not zero-cost approval. A known failed requirement is failure. Either state prevents PASS. `NO_EDITABLE_CONTENT` records an unchanged document that contained no editable prose; it does not claim 31 measured passes.

## Parameter definitions

Every parameter is mandatory in both profiles. Rubric 3.3 defines 31, chosen because they separate AI-style from human prose ([parameter-selection.md](parameter-selection.md)); their questions, defect criteria and writer fixes are listed in [parameters/README.md](parameters/README.md), recorded in the [bundled policy](../../rust/battery/bundled.json). Floors are corpus proxy floors within 0.30–0.70 (`proxy_floors.json`), or 0.70 where no corpus evidence matches the rubric. Their presence is an enforceable policy; empirical validation is tracked separately.

Profiles never exempt a parameter. Where a genre or profile legitimately uses a pattern (passive voice in academic methods, nominal style in legal text), the exemption is written into that parameter's "not a defect" criterion, so the judge applies it in context.

## Measurements and optimization

A Noul score is evidence that a proposition holds. It is not a fraction of a document that is “good.” Style Nouls ask whether a defect is present, and the parameter's score is 1 − P(defect); the raw probability is kept with each record. The `plain` Score rubric provides a distribution over ordered levels. Two outputs with the same expected level can have different probabilities of falling below the acceptable level. The gate therefore uses:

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
