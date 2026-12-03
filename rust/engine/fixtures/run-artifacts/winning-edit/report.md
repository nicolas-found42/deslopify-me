# Deslopify report

**Outcome:** PASS: all 31 mandatory floors and preservation checks passed final document verification.
**Rounds:** 1 | **Elapsed:** 1s | **Cost:** jev $0.0781 (5 calls), writers $0.0312 (1 calls), total $0.1094
**Mandatory parameters:** 31/31 meet their floor (the input met 30/31). **Descriptive mean:** 0.989 (input 0.965). A mean never authorizes acceptance. Every parameter must pass on all required scopes and the final assembled text.
**Certification:** PASS. Candidate SHA-256: `bdd1c4603f86310166e5b1c58565c1e3e8d33cc32941b80473f2d61dba8e45ea`. Policy: `73ae41aec4806cddc443622d9e0d17354d33279f2a1ad4df3eee10b46d7b5ea9`.
**Calibration:** per-parameter calibration status is recorded in evaluation.json. Provisional floors are policy choices, not validated accuracy guarantees. Repeated calls check stability; the final document verifier uses a separate review prompt and semantic audit, not a statistically independent model.
**Words:** 10 in, 8 out; 80% of the input's words survive in order.

## Result

```text
The team measured 24 samples at 4 °C.

```

## Writers

tries = calls made; valid = passed the gates and were scored; elite = entered the top-5 archive; wins = produced a new best. ttft = mean seconds to the first token; latency = mean (slowest) seconds per call; tok/s = tokens per second once generating.

| model | tries | valid | elite | wins | errors | skipped | cost | ttft | latency (slowest) | tok/s |
|---|---|---|---|---|---|---|---|---|---|---|
| fixture/editor | 1 | 1 | 1 | 1 | 0 | no | $0.0312 | 0.1 s | 0.2 s (0.2 s) | 160.0 tok/s |

## Where the tries ended

planned 1, written 1, content_passed 1, meaning_passed 1, tries 1, scored 1, elite 1.

## What changed

Dropped from the input: “in total.”

## Required parameters still below their threshold

None. Final preservation and verification must also pass before the result is certified.

## All 31 parameters

| id | req | needs | input | final | parameter |
|---|---|---|---|---|---|
| rule_of_three | yes | 0.70 | 0.99 | 0.99 | Does the text pad points into groups of three (three adjectives, three parallel phrases) where the source supports fewer? |
| list_overuse | yes | 0.70 | 0.99 | 0.99 | Does the text chop connected reasoning into bullet points where the relationships between the points are lost? |
| paragraph_uniformity | yes | 0.70 | 0.99 | 0.99 | Do the paragraphs follow one mechanical template (same length, same opening move, same closing move) regardless of content? |
| opener_repetition | yes | 0.30 | 0.99 | 0.99 | Do consecutive sentences keep starting with the same word or construction? |
| bold_leadin | yes | 0.70 | 0.99 | 0.99 | Does the text add bold 'Label:' lead-ins to lines or bullets that the original did not have? |
| bold_emphasis | yes | 0.70 | 0.99 | 0.99 | Does the text scatter bold or italic emphasis across ordinary words? |
| heading_style | yes | 0.68 | 0.99 | 0.99 | Does the text use Title Case headings or headings out of proportion to its length? |
| format_mismatch | yes | 0.70 | 0.99 | 0.99 | Does the text use formatting (Markdown headings, bullets, bold, tables) that does not fit its genre or destination? |
| stock | yes | 0.30 | 0.99 | 0.99 | Does the text use generic stock vocabulary (delve, tapestry, seamless, leverage, robust and similar) where a plain or specific word would do? |
| plain | yes | 0.64 | 1.00 | 1.00 | Which level describes vocabulary accessibility and precision for the intended audience and profile? |
| copula_avoid | yes | 0.70 | 0.99 | 0.99 | Does the text use 'serves as', 'stands as', 'acts as', 'functions as' or 'boasts' where is, are or has would say the same? |
| participle | yes | 0.70 | 0.99 | 0.99 | Does the text tack on trailing '-ing' clauses that add shallow significance commentary ('..., highlighting its importance')? |
| both_sides | yes | 0.70 | 0.99 | 0.99 | Does the text add reflexive 'on the other hand' balance that the source does not support? |
| challenges_formula | yes | 0.70 | 0.99 | 0.99 | Does the text use the formula 'Despite its challenges, X continues to thrive' or similar challenges-then-bright-future framing? |
| enumeration_scaffold | yes | 0.61 | 0.99 | 0.99 | Does the text scaffold ordinary prose with 'Firstly, Secondly, Lastly' markers? |
| transition_overuse | yes | 0.70 | 0.99 | 0.99 | Does the text open sentences with padding transitions (Moreover, Furthermore, Additionally, Notably, Ultimately) that add no logical link? |
| urgency_frame | yes | 0.70 | 0.99 | 0.99 | Does the text use stock urgency or era framing ('now more than ever', 'in today's fast-paced world', 'in an era of')? |
| reader_address | yes | 0.53 | 0.99 | 0.99 | Does the text use scripted reader address ('you might be wondering', 'let's explore', 'imagine a world')? |
| positive_skew | yes | 0.70 | 0.99 | 0.99 | Is `text` more one-sided than `original`: does it drop or soften a cost, limitation, caveat, risk, doubt or negative detail that `original` states? |
| generic_content | yes | 0.70 | 0.99 | 0.99 | Is `text` more generic than `original`: does it replace a specific detail from `original` with a generic claim, or add a sentence that would fit a text on any topic? |
| chatbot | yes | 0.30 | 0.99 | 0.99 | Does the text contain assistant pleasantries, offers of further help, or user-praise formulas? |
| ai_disclosure | yes | 0.70 | 0.99 | 0.99 | Does the text contain AI self-references or knowledge-cutoff disclaimers ('As an AI language model', 'as of my last update')? |
| meta | yes | 0.30 | 0.99 | 0.99 | Does the text use self-referential signposting or announce what it is about to say ('It's important to note', 'In this article we will')? |
| throat | yes | 0.42 | 0.99 | 0.99 | Does the document open with warm-up framing (scene-setting, restating the request, generic context) instead of substance? |
| closer | yes | 0.30 | 0.99 | 0.99 | Does the document end with a generic upbeat takeaway, moral or bigger-picture prediction? |
| section_summary | yes | 0.44 | 0.99 | 0.99 | Does the text insert 'In summary' / 'In conclusion' / 'Overall' recaps that restate what was just said? |
| paragraph_wrapup | yes | 0.36 | 0.99 | 0.99 | Do paragraphs end with a wrap-up sentence that restates the paragraph's point? |
| puffery | yes | 0.30 | 0.99 | 0.99 | Does the text use promotional superlatives, inflated claims of significance or legacy, or cheerleading? |
| pep | yes | 0.55 | 0.99 | 0.99 | Does the text add a cheerleading, pep-talk tone that the source and audience do not call for? |
| voice | yes | 0.30 | 0.20 | 0.99 | Does the text shift register, adopt a canned persona, or read as generically machine-written for its genre? |
| faithful | yes | 0.55 | 1.00 | 0.95 | Does the rewrite keep every substantive source assertion and add nothing unsupported? |
