# Academic preservation

Academic editing should change expression while retaining the source’s assertions, uncertainty, attribution, units, and proposed or completed status. `--profile academic` adds conservative admission rules to the existing rewrite loop.

## Exact material

The Markdown recognizer in `preservation.py` protects common straight and curly quotations, block quotations, headings, pipe-table rows, fenced and inline code, Markdown links, URLs, email addresses, author-year parenthetical citations, numeric citations, footnotes, and LaTeX citation commands. A reference section headed Sources, References, Bibliography, or Works Cited is frozen through the next heading of the same or higher level. Numbered headings such as `## 6. Sources` work.

Protected strings must retain their characters, occurrence counts, and order. The same spans are excluded from style scoring so a quotation containing “unlock” is not treated as prose to rewrite. The unit splitter preserves separators and never cuts an identified protected span. Frozen blocks are copied directly.

This is a bounded Markdown recognizer. It does not parse Word/PDF files, validate APA formatting, understand every citation convention, or establish whether a cited source supports a claim. Unrecognized forms still need review. Exact protection can be deliberately conservative: modifying a cited title, table formatting, or a quoted word requires a separate author edit.

## Numeric and entity checks

Editable numeric tokens retain their occurrences and order, including signs, currencies, percentages, decimals, and scientific notation. This rejects deleting a duplicate amount, changing a negative figure to a positive one, and swapping two differently valued figures. Detected original names must survive, and new detected names are rejected.

These checks are not a complete fact model. The same digits can be attached to different labels, a unit can change from million to billion, and a sentence can invent an inference without introducing any new number. Name recognition is heuristic. Semantic review addresses these cases rather than claiming a regex proves factual equivalence.

## Meaning review

`JevScorer.audit` asks independent typed Noul questions against the same state:

1. For each source prose sentence, does the rewrite retain every substantive assertion with the same relationships, units, conditions, qualifications, attribution, and certainty?
2. For each rewritten prose sentence, is every substantive assertion supported by the original?
3. For each original citation occurrence, is it still attached to the same assertion?

The splitter keeps common abbreviations and inline quotations/citations together. A sentence can contain several claims; these are review passages, not an automatically extracted exhaustive fact database.

Every required semantic answer must reach 0.85. A probability below 0.30 indicates likely failure; intermediate values require review. Both outcomes reject the candidate from the archive. Missing, invalid, nonfinite, or empty answers never become acceptance. A failed API call is recorded as an error, and the candidate is not accepted. A missing academic audit implementation stops the run.

The existing whole-passage fidelity score remains an additional check. Strong style or fidelity scores cannot override an uncertain sentence-level audit. The source remains an available fallback. A final whole-document exact check runs before the result is returned; a failure returns the original with an error status.

Probabilities are fallible model judgments. In live probes, changing “robust” to “reliable” was treated as uncertain; these terms can differ in technical writing. The conservative behavior is to retain the source, not repeatedly reword questions or lower thresholds until the candidate passes.

## Style policy

Academic mode makes sentence length, conjunction counts, comma counts, short-sentence runs, dashes, and hedges advisory. Their scores remain visible in the report and TUI. They cannot force the removal of meaningful uncertainty or turn a valid technical sentence into a chain of fragments. The writer receives academic instructions at system-prompt priority, including when a custom system prompt is used.

General mode retains its stricter style policy. Both modes benefit from exact-span protection and numeric occurrence checks. Only academic mode requires the additional bidirectional semantic audit.

## Reporting and failures

CLI runs retain the input, result, candidate events, semantic probabilities, and credential-free SDK request/response payloads. These files contain the submitted writing and should be treated accordingly. The TypeSafe SDK uses `OPENROUTER_API_KEY` through OpenRouter; writer models receive the editing input too.

Unknown or invalid provider cost stops editing rather than being counted as free. The run budget is still a stopping target checked between rounds, not a provider-enforced spending cap: concurrent requests and a current round can overshoot it. Provider pricing and writer availability remain external dependencies.

Runtime errors return a nonzero CLI status and do not overwrite the requested output file. A run that ends at a budget, round, or patience limit may write its best checked candidate while returning nonzero because the style completion criterion was not met. Read the outcome in the report.

## Validation

`uv run --locked pytest -q` runs offline regression tests with fake scorer/writer ports. It does not call APIs. The tests exercise admission through the real engine, not just helper functions: uncertain omissions and corrupted quotations cannot replace the source, valid edits can, frozen documents round-trip exactly, and CLI failures preserve existing outputs.

`tests/live_academic.py RUN_DIRECTORY` is an explicit opt-in probe using synthetic passages and the project’s actual SDK integration. It is excluded from pytest by its filename. Obtain approval and a budget before running it; its payloads and answers are retained in the chosen directory. The small probe set and offline suite are not a substitute for blinded human evaluation on complete papers.
