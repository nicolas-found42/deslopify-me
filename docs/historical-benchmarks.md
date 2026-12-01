# Historical benchmark claims

This is the pre-hardening README, retained for provenance. Its claimed 179-test suite and retained lab/bench directories were absent from the supplied snapshot. The results below were not reproduced during the academic-preservation work and do not describe the current version. See the current README for verified checks.

# deslopify-me

Give it any text. It returns the same text without AI-slop patterns: the same meaning, facts, numbers, names, links and structure,
minus run-ons, "and" chains, comma splices, em dashes, stock AI vocabulary, hedges, filler, chatbot phrases, announcing,
pep-talk, "not X but Y", tacked-on "-ing" clauses and generic closing lines.

Two cheap writer models (DeepSeek V4 Flash and Mistral Nemo, each on the fastest OpenRouter provider under $0.05 in / $0.08 out per
million tokens) edit the text. TypeSafe Jev grades every try on a 28-parameter slop battery and checks that the content survived.
A typical paragraph takes one to three minutes and about one cent.

- **Jev is called only through the TypeSafe Python SDK** (`typesafe-sdk`, `base_url=https://openrouter.ai/api`, model `jev-1.13`).
  No Jev MCP server or tool wrapper anywhere.
- Key: `OPENROUTER_API_KEY` from the environment (exported by `~/.zshenv`, so run under zsh). Never printed.
- Every threshold, phrasing and design choice below was picked by a Jev experiment or a Jev-graded run, not by an LLM's opinion.

## Run

```sh
zsh -c 'uv run deslop.py draft.txt'                 # result on stdout, log on stderr, report in runs/<timestamp>/
zsh -c 'uv run deslop.py draft.txt -o clean.txt'
pbpaste | zsh -c 'uv run deslop.py -' | pbcopy
zsh -c 'uv run deslop.py draft.txt --tui'           # live TUI, best in 150x44+ (190x56 shows everything)
./watch.command                                     # clipboard in, TUI, result back on the clipboard
uv run pytest                                       # 179 offline tests, no network
zsh -c 'uv run python bench.py'                     # live benchmark on the corpus (about $0.15, 10 minutes)
```

Useful options: `--budget 1.0` (dollars per run), `--allow robust,landscape` (stock words that may stay, for a text about statistics or
gardening), `--tolerance 1`, `--polish 3`, `--patience 6`, `--k 12`, `--writers a/b,c/d`, `--system-file prompt.txt`,
`--threshold 0.8` (one bar for every parameter instead of each parameter's own). Exit code 0 when the text passes, 1 when it does not.
In the TUI: `1`-`9` show a unit of a long text, `0` follows the lead, `s` (or a click on the bottom row) stops after the round.

Formatting is preserved: headings, list items, tables, code blocks and links stay, paragraph breaks stay, bold labels stay if they were
there. Length is not targeted; slop padding is removed, so the text usually gets shorter (a gate stops it from collapsing).
One best text comes back, not variants.

## What a run does

1. **Split.** The text is cut at paragraph breaks into units of about 220 words (`units.py`). A unit that holds only code, headings or
   tables is frozen and comes back untouched. Each unit is its own search; writers, budget and the seen-set are shared.
2. **Score the input** on the battery (below). A text that already passes everything comes back unchanged without a single writer call.
3. **Rounds.** Each round, each active unit gets `k` tries spread over the writers. A try is one of ten focused edits ("split the longest
   sentences", "cut filler", "plain words", "open directly", "restore lost content", a crossover of two archive texts, ...) or a
   Jev-guided *contrast* (the parent's most fixable failing parameters, and a sibling that does better on them). Writers see the computed
   breaches quoted back ("17 words over", "comma splice: ...joins two sentences..."), the failing rules, the original text, and what
   did not help before. Temperature is random in (0.2, 0.5).
4. **Gates, in order, cheapest first** (`spec.check`, `engine._run`): numbers, links, code spans and names of the source all survive and
   none are added; headings, list items, tables and code blocks unchanged; length between 0.2x and 1.3x of the source; a try that breaks a
   rule gets one *repair* re-ask that lists the broken rules; no duplicates; at least 15% of the source's substantive words kept; and
   Jev's `faithful` question on the pair (original, rewrite) at 0.55 or above.
5. **Score** the survivors on the whole battery, keep the best five as parents.
6. **Rank** (`engine.objective`): cost = failing slop parameters + 30 x the shortfall below the faithfulness bar, then the slop parameters'
   shortfall in steps of 0.1, then the content kept in steps of 0.05, then the mean. Content comes before slop because deleting a sentence
   is the cheapest way to remove its slop.
7. **Stop.** A unit passes when `faithful` is at its bar (0.7, never waived) and at most `--tolerance` (1) slop parameters fail, confirmed by
   a second scoring in shuffled question order. It then keeps trying until `--polish` (3) rounds pass without a new best, or `--patience`
   (6) if something still fails. The run also ends at the `--budget`, on a stop request, or when the writers stay unreachable for three
   rounds. A transient network error never trips a writer's circuit breaker; a model that errors three times in a row does.

Why a tolerance of 1: the hand-written plain versions in the corpus fail 1.06 of the 26 required parameters on average (nine of 18 fail
none, two fail four). Demanding zero asks for more than plain human writing delivers.

## The battery (`battery_deslop.json`, built by `make_battery.py`)

28 parameters, 26 required. A text passes a parameter at the parameter's own threshold.

| kind | parameters |
|---|---|
| computed in code (11, exact, bar 0.8) | sentence over 25 words; more than 3 conjunctions in a sentence; "and" density; more than 3 commas in a sentence; four short sentences in a row; **comma splice**; em/en dash and spaced hyphen; `!` and emoji; stock AI words; chatbot, filler and announcing phrases; "not just X but Y" |
| meaning gate (1, required) | `faithful`: Jev on (original, rewrite), bar 0.7 |
| Jev, required (14) | filler adverbs, hedges, stock AI vocabulary, chatbot phrases, meta-commentary, throat-clearing, pep-talk, puffery, padding, "not X but Y", tacked-on "-ing" clause, vague attribution, generic upbeat closer, plain words (a three-level Score) |
| Jev, advisory (2, shown, in the mean, never block) | a person's voice, no vague declaratives |

Each `source` field in the JSON cites the GitHub rule set it comes from (stop-slop, anti-ai-slop-writing, humanizer, marketingskills,
slop-guard, circleci-docs) and the lab evidence for its phrasing and threshold. Code and links are masked before any prose check.

## Evidence (Jev experiments; results in `lab/`, scripts at the repo root)

**Corpus** (`corpus.py`): 12 hand-written pairs of the same content, sloppy and plain, in 12 genres; 5 plain human-style texts; a
held-out set of 8 texts written after the thresholds were chosen (an essay, docs with a table and code, an assistant reply, a review, a
formal notice that must stay formal, a note that must stay unchanged, bullets, an 8-paragraph memo).

**`lab_slop.py` (19 candidate parameters x 2-3 phrasings, 638 Jev calls, $0.03).** For each: AUC of plain text against the same text with
*one* pattern added by code (`labkit.py` injectors), AUC against the hand-written sloppy texts, and the mean score on plain text. The
phrasing with the best AUC (ties: the higher plain mean) is kept; the threshold is the 10th percentile of the scores plain texts get
(clamped to 0.5-0.8), so about 90% of plain texts clear it. 14 parameters separate with AUC 0.97-1.0 and plain mean 0.8 or more:
required. Voice (AUC 0.92) and vague declaratives (0.99) separate but plain text scores 0.51 and 0.60 on them: advisory. Dropped:
active voice (AUC 0.76), one idea per sentence (plain text scores 0.47), and sentence-length variation, which scored the sloppy texts
*above* the plain ones (AUC 0.15 on them).
- **Prefix:** adding "`text` is a piece of writing." to every question changed nothing (mean AUC 0.964 without, 0.962 with). No prefix.
- **Noise:** the per-parameter sd of Jev's score over four shuffled orderings is 0.002-0.016, mean 0.008. Hence the confirmation re-score
  and the steps in the objective.

**`lab_gate.py` (13 sloppy -> plain pairs against 49 meaning-breaking variants: a dropped sentence, an invented claim, a changed number,
a flipped statement, an unrelated text; 762 Jev calls).** The question "Is `rewrite` a plainer wording of `original` that keeps all of its
facts and adds none?" had AUC 0.97 and balanced accuracy 0.93-0.94 (cut 0.60-0.63). No other fidelity, omission, contradiction, fact-guard or
per-sentence coverage question, and no combination, beat it. Invented, changed-number, flipped and unrelated variants all score 0.48 or
lower, so the hard gate is 0.55. A dropped sentence is the hard case (AUC 0.89, best cut 0.73), so the *parameter* bar is 0.7.
Lexical overlap and content-word recall are weak (AUC 0.68-0.69) and only used as a floor against unrelated text (15%).

**Whole-run decisions (`bench.py`, Jev metrics on outcomes plus held-out Jev phrasings the battery does not use):**
- Making `faithful` a scored parameter with its own bar raised holdout faithfulness from 0.54 to 0.69-0.73 at the same slop reduction.
  Before, the winners were the shortest texts: deleting a sentence is the cheapest way to remove its slop.
- Tolerance 1 instead of 0: passes went from 1/6 to 5/6 on the six hardest texts.
- Speech acts in the writer prompt (an apology, thanks, a sign-off or an offer of help stays, as one plain sentence): 5/8 pass instead of
  3/8, mean 0.898 vs 0.888, holdout faithfulness 0.623 vs 0.590. Baked into `engine.SYSTEM_PROMPT`.
- Polish rounds after a pass: 5/8 pass vs 3/8 without, holdout faithfulness 0.623 vs 0.586, slop about equal.
- Temperature (0.2, 0.5) vs (0.5, 0.9) vs (0.8, 1.1) vs (0.2, 1.0): no difference beyond noise; the default stays.
- Steps in the objective: a text that was already plain had half its words rewritten for a 0.02 gain on one parameter.
- Writer client: 35 s timeout and no hidden SDK retries (hung calls had cost 90 s a round); connection errors retried, never tripped
  the breaker (one network blip had ended three runs after two rounds).

## Results

`bench/20261003-*-final3` (all 21 texts: the 12 corpus pairs' sloppy side and the 8 held-out texts and one that must not change; both
default writers, $0.20 budget per text):

| | input | output |
|---|---|---|
| texts that pass (at most 1 slop parameter failing, content kept) | | **15 of 21** (earlier full runs of the same code family: 13, 15 and 17 of 21; the run-to-run spread is that large) |
| required parameters passing, of 26 (19 texts that needed work) | 15.8 | **25.2** |
| mean score over all 28 parameters | 0.688 | **0.894** |
| Jev holdout slop score (phrasings the battery does not use) | 0.448 | **0.673** |
| holdout faithfulness, output against input (two phrasings the gate does not use) | | **0.70** (hand-written plain versions: 0.71) |
| computed rule breaches (dashes, `!`, stock words, splices, long sentences, ...) | 54 | **0** |
| already-plain note / formal notice | | both returned character for character |
| cost for all 21 texts | | $0.145 (about $0.007 a text) |

Per-text tables, the texts in and out, and every report are in `bench/`. The `ab-*`, `temp-*`, `tol-*` and `w30-*` directories are
the A/B runs behind the decisions above (the earliest ones predate later fixes, so compare within a pair). **Writers:** Llama 3.1 8B alone, on the 8 hardest texts, gave holdout slop 0.600 against
0.674 for the two default writers, 0/8 passes against 3/8, and cost more ($0.097 against $0.067). The defaults stay.

Honest limits:
- The thresholds were calibrated on 17 plain texts; the corpus is English and short. Jev's slop questions are a proxy for "reads like AI",
  not a detector: the holdout phrasings are Jev too.
- Single paragraphs stall at one failing parameter more often than long texts (pep, closer, chatbot, throat); the tolerance of 1 is what
  lets those pass. A phrase such as "Ask me if you have questions" is both a speech act the author meant and, to Jev, a chatbot phrase.
- A text that is formal on purpose is checked against the same battery; the bar for hedges flags "may". `--allow` only covers stock
  words. Formal register is kept (the writers are told to), but a "may" can still be reworded.
- Slop-heavy sources lose their puffery claims ("elegance", "innovation"). That is the point, but it lowers the fidelity scores.
- Two thirds of the tries on a short text are duplicates of an earlier one; they cost almost nothing.

## Files

`deslop.py` CLI and threads · `engine.py` Jev scorer, writers, gates, objective, the island loop, report · `spec.py` the computed rules,
content gates, source analysis, normalisation · `units.py` splitting a long text · `battery.py` + `battery_deslop.json` parameters ·
`make_battery.py` builds the battery from the screening · `tui.py` live UI · `state.py` shared run state ·
`corpus.py` sloppy/plain pairs, held-out texts, corruptions · `labkit.py` statistics, Jev client, slop injectors ·
`slop_candidates.py` + `lab_slop.py` phrasing screen, prefix and noise tests · `lab_gate.py` meaning-gate screen ·
`bench.py` live benchmark · `tests/` offline tests (fakes for Jev and the writers).

Re-run the evidence: `uv run python lab_slop.py` then `uv run python make_battery.py`; `uv run python lab_gate.py`;
`uv run python bench.py`. Compare writer prompts with `bench.py --system-file`, writers with `--writers`.
