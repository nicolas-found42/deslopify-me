# Why runs end INCOMPLETE, and what to change

Research of 2026-12-02. The goal is that a run ending `INCOMPLETE` is rare, without weakening meaning preservation.

Two investigations fed this note:

- **Local evidence.** Every `events.jsonl` and `history.json` under `bench/20261201-171430-fix-round2b` through `bench/20261202-152832-fix-round9`, plus `runs/20261202-180704`. They were read offline with `observe.py report` and read-only scripts. The engine code paths behind each failure were traced.
- **Outside methods.** Paper abstracts and official docs, listed under [Outside evidence](#outside-evidence). Only abstracts were read, so their numbers are each paper's headline result on its own task.

No published work tests a rewrite against 31 simultaneous style floors with a calibrated judge. Every mapping onto deslopify-me below is a transfer to be tested, not a measured result.

## Measured: what ends runs

**Patience ends them, not limits.** All 24 `INCOMPLETE` runs that recorded a `run_end` ended with "no new best in N rounds". None ended on budget, time, a round limit or a stop. Costs were $0.004–0.08 against a $0.10 budget. Across the 8-text bench, `INCOMPLETE` counts per round were 2–3; two of the 8 texts are already clean.

**Most tries are wasted before scoring.** Of 3,653 recorded tries:

| outcome | tries | share |
|---|---|---|
| duplicate | 2,071 | 56.7% |
| writer rate-limited (429) | 822 | 22.5% |
| scored | 468 | 12.8% |
| meaning audit | 265 | 7.3% |
| content gates | 20 | 0.5% |

In the 11 `INCOMPLETE` runs of 2026-12-02, duplicates took 59.6% of try-seconds.

**Duplicates grow with the round, not with temperature.**
- The duplicate rate rises from 0.50 in round 1 to about 0.87 from round 7.
- It is flat across temperature: 0.75 at 0.2 and 0.71 at 0.5.
- It is highest for contrast tries (0.81). Their prompt is identical for every try on the same parent: `fixable_targets` is cached per unit and text (`engine.py:1560–1582`), and the sibling is a `max(...)` (`engine.py:1825`).
- `docs/notes/parameter-selection.md` records that two prompt-only countermeasures did not change the rate.

**Some parameters are never fixed by any scored try.** These counts cover runs where the input failed the parameter and at least 30 tries targeted it:

| parameter | runs where it was never fixed | tries targeting it | tries that fixed it |
|---|---|---|---|
| pep | 12 | 2,453 | 126 |
| closer | 7 | 1,183 | 41 |
| rule_of_three | 6 | 830 | 26 |
| challenges_formula | 6 | 878 | 4 |
| paragraph_uniformity | 5 | 380 | 0 |
| puffery | 4 | 1,147 | 135 |
| stock | 3 | 1,484 | 137 |

**On slop-dense text, the meaning audit protects the slop.** In `runs/20261202-180704`, 77 of 90 audits rejected the try. The source passages most often ruled "not preserved" were hype:

| passage | rejections |
|---|---|
| "…robust, seamless and holistic approach … game-changer." | 51 |
| "Together, we can achieve anything!" | 44 |
| "In conclusion, the future of work is bright." | 38 |

The passage with the run's real numbers accounted for 18. Only one rejection sat in the [0.50, 0.55) near-floor band, so re-checks rescue almost nothing here.

The closing-line waiver of commit `0d1d757` is the precedent. The climate essay was `INCOMPLETE` in bench rounds 3–6 and `PASS` in rounds 7–9 after it. That change was not isolated from other changes.

**Writers get thin feedback after a meaning rejection.**
- The note names question IDs without the passage text (`engine.py:1941`).
- All tries share one five-entry note queue (`engine.py:1211`).
- A rejected try's style gains are discarded.

**Patience counts rounds that audited nothing.** In 114 of 220 non-winning unit-rounds (52%), no try reached the audit or scoring, yet patience was spent (`engine.py:2066`). Late wins after three or more stagnant rounds were rare: 6 events, 2 reaching 0 failing. That count is survivorship-biased.

**Rate-limited writers keep their slots.** Transient errors never trip the breaker, so a writer returning 429 keeps its share every round. In `runs/20261202-180704`, Groq made 24 failed calls out of 28.

**Four FAILs were near misses at final validation.** Each failed by a hair on the assembled document, then returned the original without resuming the search (`engine.py:1735–1750`).

**Measured cost of the audit.** In `runs/20261202-180704`, `audit:candidate` cost $0.0514 of the $0.0796 total (65%).

## Outside evidence

- **Search with an external verifier works; self-correction without one does not.**
  - Large Language Monkeys raised SWE-bench Lite from 15.9% to 56% by sampling with a verifier ([2407.21787](https://arxiv.org/abs/2407.21787)).
  - Self-correction without external feedback can make results worse ([2310.01798](https://arxiv.org/abs/2310.01798), [2406.01297](https://arxiv.org/abs/2406.01297)).
  - Jev is an external, calibrated verifier, which is the favourable case.
- **Reflective evolution with a per-objective frontier is the closest match to this search.**
  - GEPA beat GRPO by 6% on average with up to 35x fewer rollouts. It keeps a Pareto frontier and reflects on failures ([2507.19457](https://arxiv.org/abs/2507.19457)).
  - OPRO shows past attempts with their scores in the prompt ([2309.03409](https://arxiv.org/abs/2309.03409)).
- **Optimizing hard against a proxy judge eventually lowers the true quality** ([2210.10760](https://arxiv.org/abs/2210.10760)). This supports keeping the meaning audit as a hard gate rather than a scored objective.
- **Diversity can come from the request, not the temperature.** Verbalized Sampling raised diversity 1.6–2.1x without losing accuracy ([2510.01171](https://arxiv.org/abs/2510.01171)).
- **Cascades buy quality cheaply.** FrugalGPT matched GPT-4 at up to 98% lower cost ([2305.05176](https://arxiv.org/abs/2305.05176)). TypeSafe's [extraction cascade](https://docs.typesafe.ai/cookbooks/sde_cascade.md) escalates to a stronger model only when a Jev check fires.
- **Edit-based editing keeps outputs close to the input.** Examples are Felix ([2003.10687](https://arxiv.org/abs/2003.10687)) and CoEdIT ([2305.09857](https://arxiv.org/abs/2305.09857)). Deterministic prose rules with replacements are routine in Vale ([styles](https://docs.vale.sh/topics/styles)).
- **Claim-level checking separates content from rhetoric.**
  - FActScore checks atomic facts ([2305.14251](https://arxiv.org/abs/2305.14251)).
  - Claimify extracts a claim only when its reading is confident ([2502.10855](https://arxiv.org/abs/2502.10855)).
- **TypeSafe's own chaining patterns.** These are each a documented pattern for when one Jev answer should build the next request:
  - [screen with a Noul first](https://docs.typesafe.ai/patterns/noul-screen.md);
  - [speculative fan-out](https://docs.typesafe.ai/patterns/fan-out.md);
  - "select instead of generate" ([value extraction](https://docs.typesafe.ai/cookbooks/pre_parsed_value_extraction_cookbook.md));
  - the shrinking-options Choice loop of the [shopping cart](https://docs.typesafe.ai/cookbooks/cart_from_primitives.md).

## Ranked changes

Each change names the failure it addresses and its risk to meaning. None lowers a floor or lets a real claim be dropped.

1. **Finish the content-free passage waiver, and ask it once per unit.**
   - **Failure:** the audit protects hype sentences.
   - **What is built:** branch `fix/generic-passage-waiver`. A source passage may be dropped only when two judgments agree it carries nothing: `content_free_i` ≥ 0.70 and `deletable_i` ≥ 0.50. A passage containing a number is never asked.
   - **What remains:** the waiver questions are about the source alone, so ask them once per unit, cache them, and re-check readings near 0.70 and 0.50. That saves cost and stops one try being waived while the next is not. Also list each waived passage, with its text, in the report.
   - **Risk:** a claim read as filler could be dropped. The double judgment, the number rule and the unwaived `supported_*` checks guard against it. A live probe found one claim wrapped in hype that passed the first question (0.74) and failed the second (0.19).

2. **Sentence triage, then local edits with a regression guard.**
   - **Failure:** duplicates, meaning rejections, and parameters that live in one sentence (closer, throat, pep, challenges_formula).
   - **How:** one Jev request fans out per-sentence questions: is the sentence content-free, and does it carry each failing parameter's defect? Code then deletes waived sentences itself. Writers get only the flagged sentences, each with its one defect. A sentence edit is accepted only if no passing parameter falls below its floor.
   - **Risk:** lowest of all options, because the edit radius is one sentence.

3. **Code-level operators when duplicates saturate.**
   - **Failure:** 57% of tries are duplicates, and temperature does not help.
   - **How:** when a round's duplicate rate reaches 0.8, generate candidates in code. Options include:
     - deleting a padding transition or intensifier;
     - swapping a stock word from a plain-word map;
     - removing a "Despite its challenges," clause;
     - recombining sentences across the archive.
   - Jev then picks among them with one Choice, plus a companion Noul asking whether any keeps the meaning ("select instead of generate").
   - **Risk:** none beyond the audit, which still gates every result.

4. **Passage-addressed audit feedback and a restore operator.**
   - **Failure:** writers are told "preserved_2: uncertain" without the passage, and the rejected try is discarded.
   - **How:**
     - Quote the failing source passage and the matching rewritten passage in the note.
     - Splice the original passage back over the failing one in code, then re-audit, with no writer call.
     - Where a passage has several clauses, a shrinking-options Choice loop finds exactly which clause went missing.
   - **Risk:** none. Restoring source text can only add content back.

5. **Distinct contrast prompts.**
   - **Failure:** contrast tries repeat at 0.81.
   - **How:** give each contrast try a different sibling and a different target set. Ask writers for several candidates with distinct strategies in one call (Verbalized Sampling).
   - **Risk:** none.

6. **Count patience in audited tries, not rounds.**
   - **Failure:** 52% of non-winning rounds audited nothing yet spent patience.
   - **How:** a round counts toward patience only when at least three distinct tries reached the audit.
   - **Risk:** none for meaning. Combine it with change 3, or the extra rounds only buy more duplicates.

7. **Move slots away from rate-limited writers.**
   - **Failure:** 22.5% of tries were 429s, concentrated in one or two writers.
   - **How:** a writer that returned 429 in the last round gets fewer slots in the next, and the others take them.
   - **Risk:** none.

8. **A best text per parameter in the archive, GEPA-style.**
   - **Failure:** a parameter no parent is good at never improves.
   - **How:** keep, for each failing parameter, the text that scores best on it, and draw parents one parameter at a time (lexicase selection).
   - **Risk:** none. The audit still gates every child.

9. **Re-read regressions on untouched spans.**
   - **Failure:** `participle` fell from 0.75 to 0.59–0.67 after one-word edits elsewhere. That is outside the 0.05 re-check band, so it was never re-read.
   - **How:** when a parameter regresses in a try whose changed spans do not touch its flagged spans, re-read it with new question orders.
   - **Risk:** none. The final validation still decides.

10. **Escalate a stalled unit, and resume after a final-validation near miss.**
    - **Escalate:** after two rounds without a new best, send that unit's flagged sentences to a stronger writer, following the cascade pattern.
    - **Resume:** after a final-validation `FAIL`, reopen the search on the failing parameters instead of returning the original.
    - **Risk:** none. Both cost more.

## Built on 2026-12-02

The content-free passage waiver (change 1, without the per-unit cache yet), and six chained Jev steps in `chains.py`:

1. sentence triage, from the existing span diagnosis;
2. one-sentence writer edits spliced back in code (change 2, without the regression guard);
3. code-built variants that Jev picks among (change 3);
4. a screen before the full audit and scoring;
5. the lost-clause loop with passage-addressed feedback (change 4, without the restore operator);
6. recombination across the archive, and escalation of stalled units to a stronger writer (`--escalate`, change 10).

Changes 5–9 and the rest of 1, 2, 4 and 10 are not built.

Live runs on the slop text (`runs/waiver-slop-1`, `runs/chains-slop-1`), all `INCOMPLETE`:

| run | parameters passing |
|---|---|
| before | 24/31 |
| waiver alone | 26/31 |
| waiver and chains | 25/31 |

What the chained run showed:

- **Cost.** The chained steps ran 193 judge calls for $0.012. The meaning audit cost $0.11.
- **One-sentence edits:**
  - 42 of 116 were screened out before the audit.
  - 19 were lost because an empty reply (a deletion) was unparsable. Fixed: writers now reply DELETE.
  - The escalation writer, `deepseek-v4-pro`, ran out of tokens on 3 of 8 tries; it reasons first. Use a non-reasoning escalation writer.
- **Pick variant.** 26 of 29 tries found no variant the judge said keeps the claims.
- **Lost-clause loop.** It named "Despite its challenges" as a lost clause. This confirms that `challenges_formula` conflicts with meaning preservation on this sentence: see the next section.

## Not a fix: tells that are the only statement of a claim

Some source sentences state their claim only through the tell. For example, "Despite its challenges, the initiative continues to thrive" says that there were challenges. A faithful rewrite cannot name the challenge, so `challenges_formula` may be unsatisfiable without inventing detail.

Making such parameters source-relative would pass them but stop removing the tell. That is a product decision, not an engine change, and it is not ranked here.

## Gaps

- The 8-text bench has been diagnosed round after round, so a gain on it is not evidence of a general gain. A fresh held-out set is needed to measure changes 1–10.
- The benches ran with patience 4 and one writer model; the CLI default is patience 6.
- The waiver has one live run so far, on the slop text it was designed around.
