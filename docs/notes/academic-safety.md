# Meaning preservation in both profiles

Editing should retain the source's assertions, uncertainty, attribution, quantities, conditions and relationships. Both `general` and `academic` require the same exact checks and bidirectional semantic admission. The academic profile supplies scholarly context; it cannot downgrade a parameter to advisory.

## Exact material

The bounded Markdown recognizer protects common quotations, block quotations, headings, pipe tables, fenced and inline code, Markdown links, URLs, email addresses, citations, footnotes and reference sections. Protected strings must retain their characters, occurrence counts and order. Identified standalone protected blocks are frozen. The unit splitter preserves separators and avoids cutting protected spans.

The recognizer is not a complete Markdown, Word, PDF, APA or citation parser. It cannot establish whether a cited source is true or supports the author's claim. Conservatively protected text requires a separate author edit if its exact wording must change.

Editable numeric tokens retain their occurrences and order, including signs, currencies, percentages, decimals and scientific notation. Detected names cannot disappear or appear without support. Matching strings does not prove that a number still describes the same group, unit, measure or date; semantic review addresses those relationships.

## Bidirectional semantic admission

Each proposed edit is checked against its source in both directions:

1. Every source review passage must retain its substantive assertions, relationships, conditions, qualifications, attribution and certainty in the candidate.
2. Every candidate review passage must be supported by the source.
3. Citation and quantity relationships receive localized checks so retaining a citation string or number alone cannot establish preservation.

The audit uses source and candidate passages with offsets and context. A review passage may contain several assertions: this is a coverage ledger, not a claim that the program extracted an exhaustive formal fact model. The judge evaluates proposed passages; it does not generate factual explanations or silently fill in missing information.

Every audit item must clear its own acceptance floor. The current semantic floor is 0.55 (`preservation.AUTO_ACCEPT`), explicitly a provisional policy value. Missing, invalid, nonfinite, empty or uncertain results reject admission. The overall `faithful` parameter must also pass its battery floor. A high style score cannot compensate for any semantic failure. An unavailable audit implementation blocks both profiles.

Candidates that fail these checks never enter the eligible archive. The original remains a fallback. If a requirement cannot be satisfied without inventing missing specifics, removing meaningful qualifications or changing a protected span, the correct outcome is unresolved rather than a forced edit.

## Contextual style requirements

All 31 style and meaning parameters are mandatory. Necessary qualifiers, technical terms, genuine contrasts, purposeful short instructions, numeric ranges and meaningful punctuation can satisfy their contextual rubrics. Deterministic counts localize possible problems; they do not establish that a legitimate construction is bad writing.

`--allow` is carried through detection, judging and writer feedback. It permits a term in context, not unsupported claims or arbitrary additions. Source wording and declared profile guide voice and register; the tool must not fabricate anecdotes, mistakes or stronger opinions to make text appear human.

## Final output and failure behavior

A passing unit is provisional until the assembled document is reviewed. Final validation rechecks exact preservation, all mandatory criteria, both directions of meaning and cross-passage relationships. Evidence is bound to the actual returned text hash and scoring configuration. A question-order repeat is a stability check; the final document review is a different validation stage, not an assertion of statistically independent model errors.

`PASS` requires the full contract. A time, budget, round or patience stop may return a safely admitted candidate or the original with a nonzero CLI status. Invalid or missing evidence cannot produce success. Protected-only input is returned unchanged as `NO_EDITABLE_CONTENT`; no synthetic all-green score is created. A runtime error does not overwrite the requested output file.

Run files contain input, output, candidate events, audit evidence and credential-free provider payloads. They contain the writing submitted to the configured providers. Budgets remain stopping targets; concurrent work and final validation can incur additional cost before a limit takes effect.

## Evidence and limits

`cargo test --locked --all-features` runs offline regression tests with injected scorers and writers. They exercise the real engine's admission, fallback, reporting and output-binding behavior. They prove properties of the implementation under those test responses, not the judge's real-world accuracy.

A live diagnostic used synthetic passages to compare ordinary paraphrases with changes to uncertainty, quantities, omissions, citation assignments, conditions and attribution. The diagnostic retained its raw requests and answers. The results inform the audit design and provide no basis for repeatedly lowering floors until a single fixture passes.

Independent human evaluation on representative complete documents is still needed. Use [calibration.md](calibration.md) to separate rubric development, threshold selection and frozen evaluation, and report uncertainty when evidence is insufficient.
