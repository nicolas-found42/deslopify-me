# External resources for testing and improving the editor

A survey from 2026-12-01 of open tools, rule sets, datasets and methods that could help test the meaning audit and style gates, cross-check the Jev judge, and improve the writers. Nine research workers ran public searches and verified repos through the GitHub and Hugging Face APIs. Licences, stars and push dates are as reported on that date. **Verified** means the repo or file was opened; **lead** means it came from search results only. Downloaded corpora and their checksums are in [evaluation-data.md](evaluation-data.md).

## What this project already measured locally

These are observations from this repository's own loops, not from the sources below.

- The meaning audit rejected acceptable de-slop edits because its floor (0.85) sat inside the range where acceptable paraphrases land. On a contrast set of 19 hand-written cases (now `tests/live_meaning_contrast.py`), every meaning change scored ≤ 0.35 on its broken question, while every acceptable edit scored ≥ 0.62. That set includes the repo's own `tests/live_academic.py` cases, whose expected-acceptable "suggests → indicates" case scored 0.65.
- Swapping an intensifier for a milder one ("incredibly" → "very") reads to the judge as a change in degree (0.57–0.75). Deleting it is accepted (0.88–0.91) once the criteria say emphasis may be reduced.
- Writers lost meaning when fix lines told them to "cut" a claim along with its slop, when they restated vague slop as invented specifics ("elevate your experience" → "saves time"), and when they dropped rankings ("one of the most pressing" → "a pressing").

## Highest-value finds

| Need | Resource | Status | Why it matters here |
|---|---|---|---|
| Eval protocol for rewrite tools | [MrGeDiao/shuorenhua](https://github.com/MrGeDiao/shuorenhua) (MIT, ~2.9k★) `evals/v2.5/criteria.md`, `automation/eval/runner.py` | Verified | Frozen hashed inputs and a three-axis judge (fidelity, task, quality) with quoted evidence. Release gate: zero fidelity failures, under 10% over-editing on clean texts, and at least 5 of 7 dirty texts improved, so an unchanged output cannot pass. This is the closest published analogue to our acceptance contract. |
| Per-pattern keep conditions | [blader/humanizer](https://github.com/blader/humanizer) (MIT, ~76k★) `SKILL.md` | Verified | 26 patterns, each with a stated exception. Two-pass flow: draft, then "check the draft for dropped or changed facts", then final. A lone tell in informal text means leave it. |
| AI-tell rule lexicon | [tbhb/vale-ai-tells](https://github.com/tbhb/vale-ai-tells) (MIT, 149★) `styles/ai-tells/*.yml` | Verified | About 189 Vale rules that map onto many of the parameters (some since removed in rubric 3.1): `ServesAsDodge`, `ContrastiveNegation`, `VerbTricolon`, `ClosingPleasantries`, `StackedHedges`, `PromotionalPuffery`, `HeadingTitleCase`. These are candidates for our locators; Vale uses Go regex. |
| Bad/better example pairs | [FeedHive/ai-slop-detector](https://github.com/FeedHive/ai-slop-detector) (MIT) `patterns.json` | Verified | About 120 patterns in 9 categories, each with a `bad` and a `better` example. Good fixture and few-shot material. |
| Regex-plus-judge rules with near-misses | [DanRWilloughby/snifftest](https://github.com/DanRWilloughby/snifftest) (MIT) `rules/default.yaml`, `bench/` | Verified | Same architecture as ours. Its `not_for` near-miss lists are what our "not a defect" criteria need. Its bench seeds known faults into 166 clean paragraphs and reports that 8–20B judges miss about half. |
| Deterministic slop score | [eric-tramel/slop-guard](https://github.com/eric-tramel/slop-guard) (MIT) | Verified | 24 rules and a 0–100 score with no model. Rule weights are fitted on public-domain newspapers against synthetic slop. Useful as an independent baseline and negative control. |
| Writing-quality reward model | [Salesforce/WQRM](https://huggingface.co/Salesforce/WQRM) (MIT, 0.4B, ModernBERT) + [LAMP](https://github.com/salesforce/creativity_eval) | Verified (HF API) | Trained on expert edits of AI prose; runs locally. A second opinion on whether edits improve writing, independent of our parameters. |
| Local meaning check | [MiniCheck-Flan-T5-Large](https://huggingface.co/lytang/MiniCheck-Flan-T5-Large) (770M; [repo](https://github.com/Liyan06/MiniCheck), Apache-2.0) | Verified | Sentence-level entailment, laptop-feasible. Its rewrite-to-source direction suits `supported_i`. Source-to-rewrite completeness is not what it was built for. |
| Prompt optimisation for writers | [GEPA](https://github.com/gepa-ai/gepa) (MIT) / [DSPy](https://github.com/stanfordnlp/dspy) `dspy.GEPA` | Verified | Evolves text parameters (system prompt, fix lines) against a score plus free-text feedback, so audit rejection reasons can be fed back in. Its README claims 100–500 evaluations. |
| Minimal-edit prompting evidence | Karpo & Chernodub, [arXiv 2609.10810](https://arxiv.org/html/2609.10810v1) (GEC) | Verified (paper) | An explicit "minimal edits" constraint was the largest single gain across models; few-shot examples helped the small model. Evidence for keeping writer edits surgical. |

## Testing the judge gates

- **CheckList method** ([marcotcr/checklist](https://github.com/marcotcr/checklist), MIT; [paper](https://arxiv.org/abs/2005.04118)). Verified, but the library is stale; reuse the method. Three test types map onto our gates:
  - INV: acceptable rewrites must stay above the floor.
  - DIR: injected meaning changes must fall below it.
  - MFT: obvious pass/fail cases per parameter.
  Our contrast set is a first INV/DIR set.
- **Harnesses** (verified): [promptfoo](https://github.com/promptfoo/promptfoo) (MIT; `--repeat N` for noise), [DeepEval](https://github.com/confident-ai/deepeval) (Apache-2.0; native pytest), [Inspect](https://github.com/UKGovernmentBEIS/inspect_ai) (MIT). All are optional: plain pytest live probes already work.
- **Choosing floors** (leads; abstracts only): conformal calibration of LLM judges ([EMNLP 2025](https://aclanthology.org/2025.emnlp-main.569/), [arXiv 2602.13110](https://arxiv.org/abs/2602.13110)).
- **Judge disagreement on borderline paraphrase** (verified, paper): [FaithBench](https://arxiv.org/html/2410.13210) labels hallucinations "benign / questionable / unwanted". Its "benign" category is the analogue of our emphasis allowance.

## Independent detectors (style)

All verified unless marked.

- [Fast-DetectGPT](https://github.com/baoguangsheng/fast-detect-gpt) (MIT): gpt-neo-2.7B runs on a laptop.
- [Binoculars](https://github.com/ahans30/Binoculars) (BSD-3): needs two 7B models; the authors describe it as academic-only.
- [RADAR](https://github.com/IBM/RADAR) (Apache-2.0 code; the model card has no licence).
- Use any of them as relative before/after scores, not verdicts.
- Lead: [ARB](https://arxiv.org/html/2607.29539) benchmarks detectors on rewritten text. Read it before trusting any detector on our outputs.

## Datasets

- **Downloaded:** Beemo and MAGE; see [evaluation-data.md](evaluation-data.md).
- **Verified, not downloaded:**
  - RAID (MIT, 11.8 GB train file).
  - PERSUADE 2.0 (CC-BY-NC-SA-4.0).
  - LitBench (licence blank on the cards).
  - PAWS and ASSET/SimpEval (sentence-level).
- **No public dataset** pairs 150–250-word stylistic rewrites with human meaning ratings, or grades our 31 defects. That set has to be built (`calibration.py template`).

## Weaker or not recommended

- `sam-paech/slop-score` word lists: aimed at fiction, and the licence is unclear (NOASSERTION).
- `hardikpandya/stop-slop`: bans adverbs, passive voice and em dashes outright, with no keep-list. Use it as a phrase source only.
- Antislop sampler: needs local logits, so it doesn't apply to API writers.
- `illien-dev/quiron`: AGPL-3.0; do not copy from it.

## Gaps

- The GitHub search rate limit cut a few queries short: "unslop", "slop detector", "de-ai text", and the awesome-claude-skills and awesome-cursor-rules lists.
- The first-wave edit-based worker returned an interim report only.
- Nothing above has been run against this project's texts yet. Next steps:
  - import the vale-ai-tells and FeedHive patterns as locator candidates and fixtures, and measure their false-positive rate on the MAGE human pool;
  - add MiniCheck and WQRM as optional second opinions in `bench.py`;
  - adopt shuorenhua's release gate (over-edit rate on clean texts, no-op cannot pass) in the benchmark summary.
