# Reference-inspired editing diagnostics

The [reference corpus](../../rust/bench/reference_corpus.json) contains 35 original document families and 175 variants. Each family contains a clean passage, a seeded defect, a faithful repair, a meaning-changing rewrite, and a legitimate near miss. The corpus records genre and editing intent separately. It includes a deterministic replacement seed, original-source spans in Unicode scalar offsets, SHA-256 input hashes, provenance, and the expected editorial disposition. Source spans labeled `target` name the seeded defect. Spans labeled `protected` require exact retention for the specified task. Other spans point to semantic facts. The separate `locator_spans` field records deterministic candidates, including legitimate uses a judge should retain.

Development has 15 families, calibration has 12, and frozen evaluation has eight. Four frozen families use purpose-written technical and financial operations prose covering statistical regression, a financial ratio and its bound, test harnesses, and the literal role of a bypass valve. Four more cover an accommodation request in professional correspondence, eligibility and exceptions in a formal policy, product-review observations, and attribution in community journalism. The eight families supply 24 inputs for a matched study. The statistical family records `robust regression` as an allowed term. The other technical families exercise literal uses without preauthorizing their target phrases. All variants stay in their family split. The fixture authors supplied the labels. They are diagnostic controls and carry no independent human-review or floor-promotion status.

The [reference manifest](../../reference-projects/manifest.json) and [audit](external-resources.md) identify project revisions and inspected sources. The corpus maps all 14 projects to pinned commits. The project references supplied ideas for controls. The fixture text and labels were written for this repository, with no imported reference examples or downloaded dataset passages.

## Offline checks

```sh
cargo test --locked --test reference_corpus -- --nocapture
cargo test --locked --example reference_locator_score
cargo run --locked --example reference_locator_score > locator-score.json
```

The tests replay the seed of every family and verify each case and source span against the frozen text. The locator matrix exercises exact parameter IDs, source slices and offsets for all 15 active locators in both profiles. A disabled locator fails its positive. The matrix checks a lexical near miss for each active locator. The corpus also has contextual near misses that should remain intact even when a detector flags them.

The diagnostic run against the frozen editor implementation found 35 of 35 exact seeded style targets and 0 other-rule flags. Ten of 33 native contextual near misses still triggered the family's locator. Ten variants cover repetition and spelling diagnostics outside the native locator set. Judge answers and writer changes remain unmeasured in this offline run.

## Corpus selection

```sh
deslop-corpus-floors select --data data/external --per-domain 1 --out selection-previous.jsonl
deslop-corpus-floors select --data data/external --per-domain 2 \
  --previous selection-previous.jsonl --out selection-current.jsonl
```

Run the first command with the earlier build and the second with the new one to compare a preprocessing change. Use the same cap to isolate the change. The example varies the cap to demonstrate selection changes even when preprocessing stays the same.

The ledger records the source file hashes and normalizer version once. Each decision gives the zero-based source record position, the input hash, selected status and reason. Selected rows also carry normalized and original-source hashes and Beemo pair identity. The optional comparison joins on source row ID after verifying identical source files. It reports entered, left and changed rows with exact decisions and hashes, along with the count of unchanged selections. When selected bytes or pairing change while membership stays the same, the row is marked changed. Keep the logs with the study artifacts. The logs contain hashes and identifiers, and the downloaded files stay subject to their documented provenance and terms. [Evaluation data](evaluation-data.md)

The public CLI test exercises both directions of a cap change, records the deduplication and filtering reasons, checks Beemo pairing, identifies a changed normalized hash under the same cap, and rejects a comparison after the source corpus bytes change. Normalizer 2.0 is the identity transform for source text. The diagnostic baseline therefore has the same input and normalized hashes. Both trials on the locally downloaded corpora recorded 437,056 unique decisions. The cap-1 run selected 8 MAGE and 1,218 Beemo variants. Raising the cap to 2 added exactly eight MAGE rows and kept the other 1,226 selections. Returning to cap 1 excluded the same eight rows with the `domain_cap` reason. The comparisons record the exact IDs and hashes. [Selection trial](../../tests/fixtures/corpus-selection-evidence.json)

## Harper diagnostics

The pinned Harper CLI 3.3.0 processed the 20 Markdown cases in `ref-coordinates`, `ref-harness`, `ref-repeated-words` and `ref-spelling`, plus five explicit grammar probes. It returned 17 findings across 15 of 25 inputs. The [recorded subset and findings](../../tests/fixtures/harper-reference-diagnostics.json) contain the exact rule, matched text, and character and byte ranges. The Rust test replays both slices against the corpus and checks that every selected input has a record. The Unicode repetition probe matched `the the` at character offsets `16..23` and UTF-8 byte offsets `20..27` after `Zoë 🧪`.

Harper flagged grammatical “had had” but missed “the, the”. It found the adjacent repeated word without punctuation and produced no repetition finding across the paragraph boundary probe. The US spelling rule flagged “grey” in a mixed-spelling sentence and in a quoted label. It also flagged two accented names. These are diagnostic findings, with editor decisions governed by genre, editing intent, and preservation.

To reproduce, build `harper-cli` from the manifest's Harper checkout with `cargo build --locked -p harper-cli`. Write each listed case's exact `text` and each `additional_probes` value to its own UTF-8 `.md` file named for its case ID. Run the recorded `lint` command with empty user and file dictionaries. Its exit status is 1 when it returns findings. Convert each reported character boundary to UTF-8 bytes by taking the byte length of the source prefix up to that boundary.

## Four-input pilot

| Case ID | Split | Genre | Rationale |
| --- | --- | --- | --- |
| `ref-literal-negation-seeded` | calibration | incident | Tests whether removing an announcing phrase retains vendor attribution and the distinction between encryption and compression. |
| `ref-closing-seeded` | development | operations | Tests whether removing an empty recap retains the request to confirm receipt and its deadline. |
| `ref-courtesy-near-miss` | development | support | Uses a flagged closing phrase to make a real request and explain when the sender can act. |
| `ref-condition-clean` | calibration | manual | Checks exact retention of a clean instruction with a restart condition and a separate power restriction. |

## Project dispositions

| Project | Evidence and disposition |
| --- | --- |
| ai-slop-detector | Shipping, performance and bug-count families pair unsupported specificity with independently authored faithful repairs. These example rewrites stay in the corpus. |
| anbeeld-writing | Courtesy, redaction, literal-negation and safety-warning families cover a real support request, witness binding, vendor attribution, uncertainty and a warning repeated at the point of use. |
| avoid-ai-writing | The coordinates family exercises protected Markdown, inline code and paragraph boundaries. The offline selection ledger reports exact membership. Decline the upstream aggregate authorship score given its reported paragraph AUC of 0.501. |
| editeval | Performance, transition, prospects and quote-reading families record editing intent separately from genre and label repairs and fidelity independently. Overlap stays descriptive because the audit's meaning reversal scored higher than a faithful rewrite. |
| harper | The coordinate controls and external grammar run preserve exact source coordinates. The comparison evaluates grammar and includes both correctly flagged and legitimate usages. |
| humanizer | Real closing requests, written obligations, near misses with necessary hedges and a quantitative bound are covered by courtesy, closing, urgency, condition and leverage. A comparison of prompt wording needs matched writer outputs and independent labels. |
| proselint | The locator matrix covers all 15 active locator IDs with positive and negative controls. The repetition and spelling families and optional Harper output cover “had had”, accidental duplicates and spelling suggestions. |
| shuorenhua | Promise, quote-evidence and quote-reading cover a dropped promise, a verbatim evidentiary quote and transcript cleanup allowed by the instructions. Clean-text harm, prompt variants and reviewer disagreement require study outputs. |
| snifftest | All 35 seeds reconstruct from original passage, source range and replacement. Three-steps and closing distinguish mandatory sequence and useful endings from formulaic scaffolding. The offline diagnostic reports target recall, other-rule findings, near-miss hits and unavailable judge answers. |
| stop-slop | The literal-negation and condition families pair real restrictions with removable framing. Decline blanket removal of negation because it drops a proposition about encryption or a condition for restarting. |
| unslop | The corpus labels exact clean retention, target repairs and protected material for the blinded comparison. The offline locator score matches overlapping predictions and labels one-to-one by Unicode coordinates. It tests a broad prediction across adjacent labels, repeated phrases and reversed prediction order. The independent study scorer exercises always-unchanged and unfaithful arms with synthetic verdicts. |
| vale | The coordinates family contains Unicode before a nested image and escaped bracket, a currency amount, math, inline code and a blank-line boundary. Source checking exercises the existing Rust parser. |
| vale-ai-tells | Four original technical families are frozen in `frozen_test`. Candidate detection is recorded separately from what the judge or writer eventually does. |
| write-good | The statistical family places the allowed “robust regression” at offset zero and a later promotional “robust”. Repetition probes cover punctuation, paragraph boundaries and grammatical repetition. Scope and adjacency regressions are checked in the style work. |
