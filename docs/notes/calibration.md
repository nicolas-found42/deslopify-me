# Calibrating mandatory floors

Every parameter is mandatory. The checked-in battery uses **explicit provisional
floors** for all 31 parameters: corpus proxy floors where `proxy_floors.json` matches the rubric, 0.70 otherwise (see [parameter-selection.md](parameter-selection.md)). Those numbers are not measured
production accuracy, and the repository contains no independently human-labeled
calibration set. The semantic preservation audit has its own provisional floor;
this workflow calibrates the 31 battery decisions, while reporting the complete
document decision including observed preservation and verification checks.

A failed experiment never makes a requirement advisory, removes it, or silently
lowers its floor. It produces an unresolved result and evidence for improving the
rubric or collecting more labels.

## How much data a 31-gate conjunction needs

```bash
deslop-calibrate plan
```

With 31 independent mandatory gates, a clean passage passes all of them with
probability (1 − FPR)^31. To let 90% of clean passages through, each parameter's
false-positive rate must stay under **0.34%** (Šidák: 1 − 0.90^(1/31)). At 1% per
parameter 73% of clean passages pass; at 2%, 54%. Showing a 0.34% rate with
95% confidence takes about **880 clean passages with zero failures** (about
2,100 at the Bonferroni level the promotion check uses). Documents split into
several units compound further. `plan --target-pass`, `--confidence` and
`--parameters` explore other settings.

These numbers are why floors stay provisional and why the engine re-checks
near-floor readings rather than trusting one: a single noisy reading on any of
31 gates would otherwise reject most clean text.

## Collecting passages

```bash
deslop-calibrate template --out cases.jsonl --per-genre 40
```

writes a case manifest skeleton across 12 genres (email, memo, documentation,
support reply, formal notice, essay, academic abstract and methods, marketing
copy, personal note, meeting summary, news-style report), one document family per
passage, families split 60/20/20 into development, calibration and frozen test.
Paste a real 150–250-word human passage for each case, run the editor on it, put
the run directory in `run_dir`, then continue with `calibration.py prepare` below.

## Comparing question framings

```bash
deslop-calibrate compare-framing labeled.jsonl --out framing.json
```

scores every labelled record twice, once with rubric 3.0's affirmative
"is this defect present?" questions (score 1 − P(defect)) and once with the
inverted "is the text free of it?" questions, and counts false acceptance and
false rejection per parameter and framing. It makes live Jev calls
(OPENROUTER_API_KEY) and never changes a floor or the production framing.

On the 16-record synthetic fixture (`--diagnostic`; synthetic labels, about 88
words per record, December 2026, $0.02), at the 0.80 floor:

| framing | false accept | false reject |
|---|---|---|
| defect (production) | 2 / 10 | 72 / 870 (8.3%) |
| clean | 1 / 10 | 95 / 870 (10.9%) |

That is weak evidence: synthetic labels, short texts and only ten defective
labels. It does show the scale of the problem: per-parameter false rejection near
8% is about forty times the 0.19% budget above. It also found one rubric defect,
`paragraph_uniformity` flagging single-paragraph texts, now exempted in its criteria.

## The offline workflow

The calibration commands make no API requests. They consume scores already saved
by an editing run. Acquiring those scores through the editor can make paid model
requests; no live scoring or human validation is implied by the included fixtures.

1. Fix the rubric, model and scoring configuration using development documents.
2. Assign independent document families to development, calibration and frozen
   test splits. Keep an original and all its variants in one family and one split.
3. Collect source text, returned text and bound evaluation evidence.
4. Have at least two independent reviewers label every requirement and adjudicate
   disagreements. Reviewers should not see judge scores while making their first
   judgments. Record the annotation procedure and reviewer identifiers.
5. Freeze the test cases and labels before tuning thresholds.
6. Select floors using only calibration families. Evaluate the selected floors on
   the frozen test without changing them.
7. Promote only a complete, independently human-labeled report that satisfies the
   declared risk policy for every parameter and for the mandatory conjunction.

If inspecting the frozen test motivates a new prompt, rubric or rule, it is now
development evidence. Collect a new independent test set for the new experiment.
A digest detects edits; it cannot stop a person from repeatedly optimizing against
a test they have already inspected.

## Import actual saved runs for labeling

Create a JSONL case manifest. Each row supplies a unique ID, source-document
family, preassigned split, genre and run directory. Relative run directories are
resolved against the case manifest's directory:

```json
{"id":"memo-a-original","family_id":"memo-a","split":"development","genre":"project memo","run_dir":"runs/20261201-120000"}
```

Use all three splits across the complete case manifest. Collect clean and defective
examples for each criterion, including real failures, legitimate technical language,
required uncertainty, attribution, numerical relationships, short messages and long
documents. Include outputs selected by the actual optimization loop, not only easy
template injections.

```bash
deslop-calibrate prepare cases.jsonl --name editorial-calibration-v1 --out annotations.jsonl
```

This reads each run's `input.txt`, `best.txt`, `evaluation.json` and saved
`requests/*-request.json` / `*-response.json` evidence. It checks source and candidate
hashes, actual typed answers, and the observed served model against the dated pin.
It rejects injected scorers, missing wire evidence and a mixture of scoring
configurations. It imports observed probabilities and leaves **all human labels
null**, with no reviewers or adjudication claimed.

Fill the labels, `document_acceptable`, reviewer identifiers, adjudication status
and `annotation_protocol`. Do not turn model judgments into purported human labels.
Keep reviewer working copies separate from the scored template for blind first
judgments. The final annotated file records the adjudicated labels.

```bash
deslop-calibrate freeze annotations.jsonl --out dataset.jsonl
```

Freezing validates completed labels and records a timestamp and digest over the
test case identities, texts, source families and human judgments. It refuses to
silently refreeze changed test labels. It validates before writing the destination.

## Dataset contract

The first JSONL record is metadata. Subsequent records are document cases.

### Metadata

| Field | Required meaning |
|---|---|
| `type` | Exactly `metadata`. |
| `schema_version` | `1`. |
| `name` | Nonempty dataset identifier. |
| `label_source` | `human` or `synthetic_diagnostic`. The latter can never promote a floor. |
| `annotation_protocol` | How independent judgments and disagreements were handled. |
| `frozen_at` | Timestamp written when the test population was frozen. |
| `frozen_test_digest` | SHA-256 from `calibration.frozen_digest(records)`; generated by `freeze`. |
| `scorer` | The complete evaluator fingerprint described below. |

The scorer fingerprint contains `model`, `sdk_version`, `prompt_version`,
`rubric_hash`, `normalizer_version`, `segmenter_version`, `profile`, `audience`,
`allow_hash`, `unit_words`, `semantic_audit_version`, `semantic_floor`,
`evaluator_adapter` and `evidence_origin`. All values are strings. The current dated
model is `typesafe/jev-1.14-20261014`. The prompt version is `3.0`. The normalizer,
segmenter and semantic audit versions are `2.0`, and the semantic floor is `"0.85"`.
Human calibration can use saved Python SDK runs with the `typesafe_sdk` identity or
verified native runs with the `typesafe_rust` identity. A dataset uses a single scoring
configuration, including the adapter and its version. Injected and loopback scores
are diagnostic. The rubric digest excludes floors and calibration provenance, so promoting
floors does not change the evaluator identity. A changed rubric or pipeline requires
a new calibration population. Allowed terms, audience and profile are part of the
context, as are segmentation size and preservation policy; a calibrated floor does
not claim validation in a different context.

### Document records

| Field | Required meaning |
|---|---|
| `id` | Unique case ID. |
| `family_id` | Shared by an original and every derivative. |
| `split` | `development`, `calibration` or `frozen_test`. |
| `genre` | Nonempty genre label for stratified reporting. |
| `word_count` | Positive whitespace-separated word count of `text`. |
| `original`, `text` | Source and evaluated returned text. |
| `labels` | All 31 parameter IDs mapped to adjudicated booleans. True means the editorial requirement is satisfied. |
| `scores` | All 31 IDs mapped to finite acceptance probabilities in [0, 1] (1 − P(defect) for defect-framed questions), or null for unavailable evidence. |
| `hard_gates_pass` | Observed exact preservation, semantic preservation, repeatability and final verification checks all passed. |
| `document_acceptable` | Adjudicated full-document label. It cannot be true when any mandatory label is false. |
| `label_origin` | Must equal metadata `label_source`. |
| `annotators` | For human calibration, at least two distinct reviewer identifiers. |
| `adjudicated` | Must be true for human calibration. |
| `score_provenance` | For human calibration, observed pinned `served_models`, positive `typed_response_count` and the SHA-256 `raw_evidence_digest` imported from the run. |

Optional annotation notes and evidence paths are preserved by preparation. They do
not substitute for labels. Missing probabilities are nonapproval, never zeros
silently substituted into the sample population and never automatic passes.
For `plain`, the score is the probability mass on acceptable rubric levels 1 and 2,
not the expected ordinal level divided by two.

The loader rejects family leakage, repeated source or candidate text assigned to
different families (including a candidate reused as a different family's source),
duplicate case IDs, missing labels, malformed probabilities,
inconsistent provenance, incorrect word counts and a changed frozen test digest.
Near-duplicate sources still require human review of the family assignments.
Recorded provenance is an audit trail, not an authentication system: retain the
underlying run files and independently review label and evidence collection.

## Choose an explicit risk policy

The following values are an example of a product policy, **not empirically justified
defaults or a promise that this dataset meets them**. Both error limits are required
arguments so the tradeoff is visible:

```bash
deslop-calibrate dataset.jsonl --out calibration-report.json \
  --max-false-accept 0.05 --max-false-reject 0.10 --confidence 0.95
```

False acceptance means a truly defective case passes. False rejection means a truly
acceptable case is blocked. Threshold selection uses only the calibration split.
It considers observed score boundaries plus the current floor, requires both error
upper bounds to meet policy, and prefers fewer false rejections, fewer false
acceptances and then the least change from the existing floor.

These selection bounds are descriptive because threshold search is adaptive. The
approval evidence comes from the untouched frozen test with fixed thresholds.

## What the report measures

The report contains:

- A candidate floor or an explicit insufficient-data/no-feasible-floor result for
  **every** parameter. No missing rule is dropped.
- False-accept and false-reject counts and rates, Wilson intervals, and exact
  one-sided Clopper-Pearson upper bounds.
- Both record-level counts and document-family counts. Statistical approval uses
  independent families: any erroneous member of the relevant class makes that
  family an error. Generating 100 variants of one document does not create 100
  independent observations.
- The full conjunction of all parameter floors and observed hard checks.
- Descriptive full-document metrics by genre and word-count bands of 1–100,
  101–500 and 501+ words.
- Probability reliability bins, Brier scores and missing-evidence counts. These
  are descriptive checks, not a claim that raw Jev probabilities are calibrated.
- Dataset, rubric, manifest, scoring-context and frozen-test fingerprints.

On the frozen test, the configured confidence is controlled across both error bounds
for all 31 parameters and the full conjunction using a Bonferroni adjustment
(58 bounds). Empty positive or negative populations have an upper risk bound of 1.
Small or narrow data therefore produce `insufficient_data`, not approval.

A report is `validated` only if human provenance is complete, every parameter has a
feasible calibrated floor, every frozen per-parameter risk bound meets policy, and
the full-document conjunction also meets policy. Stratum results are descriptive;
a validated aggregate does not establish adequate coverage of an absent genre.

The 31-rule calibration does not individually calibrate each dynamic assertion in
the semantic audit. Whole-document risk measurement includes whether those audit
checks ran and passed. Any separate claim-level floor needs its own labeled
preservation examples and validation before being described as calibrated.

## Promote the complete result

```bash
deslop-make-battery --calibration calibration-report.json
```

Promotion verifies report integrity, the base manifest and rubric fingerprints,
the pinned model, complete coverage of all 31 IDs, and the frozen-test error bounds.
It stores the dataset digest and scoring context with every floor. Runtime reports
whether the complete current scoring fingerprint matches that evidence, including
the SDK, segmentation size, preservation policy, profile and evidence origin.
A mismatch does not retain the claim of validated calibration.

`python make_battery.py` without a report deliberately rebuilds the reviewed
**provisional** policy. Legacy `chosen.json` screening results cannot promote
thresholds or make criteria optional.

## Included diagnostic regression fixtures

```bash
deslop-calibrate tests/fixtures/calibration-diagnostic.jsonl \
  --out /tmp/deslop-calibration-diagnostic.json \
  --max-false-accept 0.05 --max-false-reject 0.10 --diagnostic
```

The 16 cases in eight source families have hand-authored synthetic labels and mock
probabilities. They cover technical vocabulary, meaningful contrasts, uncertainty,
multi-clause conditions, numerical binding, evaluator-steering text, a generic
ending and repetition in a long document. The only valid status for these data is
`diagnostic_only`. They exercise code paths; they do not measure Jev or human
editing quality.

The SDK import integration test uses the real SDK and engine with mocked HTTP
responses. It verifies the evidence format and rejects scalar-injected scorers;
it does not call the provider or establish production calibration.

The older `corpus.py`, `lab_slop.py` and `lab_gate.py` experiments are also
diagnostics. The live laboratory commands record model and pipeline provenance and
raw typed responses. Exploratory wording is separate from the approval rubric;
an AUC, mean or repeated request cannot automatically change a mandatory requirement.
