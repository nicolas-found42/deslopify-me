# Research behind the revised policy

This document distinguishes provider-defined behavior, useful editorial techniques and design choices made by this project. It does not claim that a community prompt or a small synthetic benchmark establishes real-world editing accuracy.

## TypeSafe Jev

TypeSafe documents Jev as a typed decision model supplied with a state and named questions. [Primitives](https://docs.typesafe.ai/primitives) are evaluated separately; question IDs are not instructions and question-order shuffling is not a new independent judge.

[Noul](https://docs.typesafe.ai/primitives/noul) returns the probability of a binary proposition. A 0.5 probability expresses uncertainty, not moderately good prose. [Score](https://docs.typesafe.ai/primitives/score) represents an ordered rubric and includes level probabilities and an expected position. The [confidence documentation](https://docs.typesafe.ai/confidence) explains why confidence derived from those same probabilities should not be treated as separate corroborating evidence. This project retains the distribution and gates on the probability of acceptable levels.

TypeSafe's [model jaggedness guidance](https://docs.typesafe.ai/model-jaggedness) describes limitations including counting and susceptibility to state content. Exact counts remain in code. Broad meaning questions are supplemented with localized source-preservation and candidate-support questions. State content is explicitly designated as evaluated data; adversarial evaluation remains necessary.

The [model documentation](https://docs.typesafe.ai/models) describes context budgets and versioning. A fixed number of questions is not a model requirement. The runtime budgets request size, pins the default judge and records the served version when supplied. The [Python retry documentation](https://docs.typesafe.ai/sdk/python/api/retries) and [response types](https://docs.typesafe.ai/sdk/python/api/types/responses) inform bounded retries and strict application-side completeness checks. Application checks are still needed when a response omits an expected answer.

TypeSafe's [System One explanation](https://docs.typesafe.ai/concepts/system-one) describes calibration as a property of prediction populations. Neither typed output nor calibration claims guarantee correctness for an individual edit. The final assessment is a separate stage with complete context, not a claim that its errors are statistically independent from earlier Jev calls.

## Deslop techniques retained

The useful common pattern in editorial tools is to locate a concrete problem, preserve the intended meaning and make a minimal effective edit. [anti-ai-slop-writing](https://github.com/git-voitenko/anti-ai-slop-writing) emphasizes context, voice and minimal changes. [DeSlop](https://github.com/ProfSynapse/DeSlop) and [de-slop](https://github.com/isatimur/de-slop) offer patterns worth reviewing, but their rules are practice examples rather than calibrated universal quality measures.

[Vale's scope documentation](https://vale.sh/features/markup) provides a useful precedent for separating prose, code and document markup. This project's bounded recognizer similarly shares an offset-preserving analysis view across candidate detection and feedback. It is not represented as a complete Markdown parser.

[W3C technique G153](https://www.w3.org/WAI/WCAG21/Techniques/general/G153) suggests short sentences in a particular readability context. It does not make a 25-word cap a universal definition of slop. Counts now identify candidates for a contextual requirement, with purpose and audience considered. The same applies to comma counts, short sentence runs, conjunctions, stock words and rhetorical contrasts.

Community “humanizer” prompts should not be imported wholesale. Their policies vary, and some versions permit adding details absent from the source. This project keeps source support mandatory and never rewards invented specificity, anecdotes or errors intended to disguise authorship.

## Meaning and evaluation

[FActScore](https://aclanthology.org/2023.emnlp-main.741/) evaluates support for atomic facts, which motivates decomposed rather than solely global judgments. Editing additionally needs the reverse direction: every substantive source assertion must survive. Supported output alone does not catch omissions. The audit therefore tests both preservation and support, with localized checks for conditions, certainty, quantities and attribution.

[Scikit-learn's threshold guide](https://scikit-learn.org/stable/modules/classification_threshold.html) distinguishes estimating scores from selecting a decision threshold. Its [calibration guide](https://scikit-learn.org/stable/modules/calibration.html) separates probability reliability from classification performance. Accordingly, this project reports false acceptance and false rejection at a chosen floor, interval uncertainty and reliability diagnostics, rather than treating AUC as proof of a suitable acceptance threshold.

Rubric development, threshold selection and final evaluation use separate document families. The mandatory conjunction is evaluated directly: good per-rule averages do not establish a good whole-document approval rate. Genre and length strata matter because longer documents expose more opportunities for a false rejection.

[Scaling Laws for Reward Model Overoptimization](https://proceedings.mlr.press/v202/gao23h.html) provides a reason to limit optimization against a single grader. Applying that concern here is a design inference, not a reported experiment on Jev or this repository. Default-off polishing, minimum-change preferences, preserved source fallbacks and a complete final assessment reduce opportunities to optimize away from the user's meaning. Held-out human evaluation remains the check on the resulting behavior.

## What is not yet established

The revised provisional floors are operational policy values. They have not been validated against a new representative human-labeled population. Synthetic fixtures establish that the calibration code handles splits, missing evidence and statistical uncertainty; they cannot calibrate Jev. The legacy corpus and historical benchmark summaries are exploratory evidence for an older policy and model configuration. They cannot support present accuracy claims.
