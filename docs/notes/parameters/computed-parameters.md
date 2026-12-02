> **Historical.** This page describes an earlier, pre-mandatory version of the scorer (28 parameters, rubric 2.0 or older). The current 56-parameter rubric is documented in [README.md](README.md).

# Computed parameters: structure and lexical

*The 11 parameters that are scored in code, with no model call. Combined from `structure.md` and `lexical.md`.*

---

<!-- Combined from structure.md -->
## Structure parameters (computed)

Six parameters about the *shape* of sentences. All are computed in `spec.py` with no model call. All are required, threshold 0.80. Scoring shape and the `step` constants are in [how-scoring-works.md](README.md#computed-parameters-the-shape-of-the-score).

They run on **prose sentences only** (`spec.prose_sentences`): headings, list items, tables and code are skipped. A short line ending in `:` (6 words or fewer) is a lead-in, not a sentence. A line of three words or fewer that ends in a comma (a greeting such as "Hi Tom,") is ignored too. Sentences split after `.`, `?` or `!` followed by a capital letter, quote or bracket.

The numeric limits come from public style rule sets: marketingskills copy-editing, slatedb simple-english, CircleCI docs (`SentenceLength`, `Max3Commas`), stop-slop and anti-ai-slop.

### `len_sentence`: no sentence over 25 words

*"No sentence in the text is longer than 25 words."*

- **Measure:** the word count (whitespace-split) of the longest prose sentence.
- **Score:** 1.0 at 25 words or fewer. Each extra word costs 0.03 beyond the first: 26 words scores 0.79, 30 words 0.67, 64 words 0.
- **Source:** the 25-word cap comes from the marketingskills, slatedb and CircleCI rule sets named above.
- **Academic profile:** advisory.

### `conj`: at most 3 conjunctions per sentence

*"No sentence in the text has more than three conjunctions (and, but, or, so, because, while)."*

- **Measure:** the most conjunctions in a single sentence. The pattern counts `and, but, or, so, yet, nor, because, while, although, though, since` (broader than the statement's list).
- **Score:** 1.0 at 3 or fewer. Each extra costs 0.15 beyond the first (4 conjunctions scores 0.79).
- **Academic profile:** advisory.

### `and_chain`: no chains of "and"

*"The word 'and' appears no more than about four times per 100 words."*

- **Measure:** the number of "and" in the prose, against a limit of 4 per 100 words (and at least 4, so a short text is not held to a fraction).
- **Score:** 1.0 within the limit, otherwise 0.79 minus 0.06 per extra "and" beyond the first.
- **Quirk:** the excess is fractional for texts over 100 words. A breach of less than one "and" scores above 0.79 and can pass (see the observed behaviour note in how-scoring-works.md).
- **Academic profile:** advisory.

### `commas`: at most 3 commas per sentence

*"No sentence in the text has more than three commas."*

- **Measure:** the most commas in a single sentence (a plain `count(",")`).
- **Score:** 1.0 at 3 or fewer, else 0.79 minus 0.15 per extra comma beyond the first.
- **Observed behaviour:** the thousands separator in a number is a comma, and it is counted. The sentence "We served 1,800 customers, 2,000 users, 3,000 vendors, 4,000 staff." has 7 commas and scores 0.34. The example sentence in [worked-example.md](worked-example-and-tuning.md#worked-example) has 6 commas, one of them inside `1,800`, and scores 0.49.
- **Academic profile:** advisory.

### `staccato`: no staccato run

*"The text never has four or more short sentences (8 words or fewer) in a row."*

- **Measure:** the longest run of consecutive prose sentences of 8 words or fewer.
- **Score:** 1.0 at runs of 3 or fewer. Each extra costs 0.20 beyond the first (a run of 4 scores 0.79).
- **Source:** anti-ai-slop "parataxis": a chain of choppy fragments is the opposite tic to the run-on.
- **Academic profile:** advisory.

### `splice`: no comma splice

*"No two complete sentences in the text are joined by only a comma."*

- **Measure:** a regular expression looking for a comma followed by a subject and a verb: `, <pronoun or determiner phrase> <verb>`. It ignores an introductory clause or word at the start of a sentence ("Since the build failed, we reran it.", "However, it works.").
- **Score:** 1.0 with no hits, else 0.79 minus 0.20 per extra hit beyond the first.
- **Why computed:** Jev cannot see comma splices. Lab experiment E6 got an AUC of only 0.59 to 0.77, so this one is done in code.
- **Limit:** it is a pattern heuristic, not a parser. It will miss splices whose subject is not a pronoun or a short determiner phrase, and may rarely flag a legitimate list.

---

<!-- Combined from lexical.md -->
## Lexical parameters (computed)

Five parameters about words and punctuation. All are computed in `spec.py` with no model call, required, threshold 0.80. The scoring shape is in [how-scoring-works.md](README.md#computed-parameters-the-shape-of-the-score): 1.0 when clean, otherwise 0.79 minus 0.20 per extra hit beyond the first.

All five look at **prose only**. Fenced code, inline code, URLs, email addresses, quotations, citations and tables are masked first, so a URL with a dash or a code sample with `!` is never counted. Matching is case-insensitive on whole words.

### `dash`: no em dash

*"The text has no em dashes, en dashes or spaced hyphens used as dashes."*

- **Counts:** `–`, `—`, a hyphen or double hyphen with a space on each side (` - `, ` -- `), and `--`.
- **Ignores:** table rows, horizontal rules (`---`, `===`), and list markers (`- item`).
- **Not counted:** a plain hyphen inside a word (`fast-paced`).
- **Observed behaviour:** an en dash in a numeric range (`pages 10–20`) **is** counted, because every `–` matches.
- **Repair:** when a writer's candidate contains dashes, `spec.normalize` turns them into commas before scoring (a formatting fix, not a content change), except that a numeric en-dash range is turned into a hyphen. Under `--profile academic` this is skipped.
- **Academic profile:** advisory.
- **Source:** stop-slop #6, humanizer #14.

### `bang`: no `!` or emoji

*"The text has no exclamation marks and no emoji."*

- **Counts:** every `!` plus every emoji code point in the ranges U+1F300 to U+1FAFF and U+2600 to U+27BF, plus U+2B50 (star), U+2B55 (circle) and the emoji variation selector U+FE0F.
- **Source:** anti-ai-slop, humanizer #18.

### `lex_stock`: no stock AI words

*"The text uses none of the stock AI words such as seamless, leverage, unlock, robust, delve or pivotal."*

- **Counts:** matches of `STOCK_RX`, the 56 alternatives below. Inflections in brackets are all matched.
- **Source:** anti-ai-slop banned words, humanizer #7.

<!-- stock-list:start -->
- delve (delves, delved, delving)
- tapestry
- evolving / digital / business / competitive / ever-changing / modern **landscape**
- realm
- leverage (leverages, leveraged, leveraging)
- seamless, seamlessly
- robust
- unlock (unlocks, unlocked, unlocking)
- unleash (unleashes, unleashed, unleashing)
- streamline (streamlines, streamlined, streamlining)
- empower (empowers, empowered, empowering, empowerment)
- elevate (elevates, elevated, elevating)
- foster (fosters, fostered, fostering)
- harness (harnesses, harnessed, harnessing)
- pivotal
- crucial
- testament
- cornerstone
- multifaceted
- intricate
- vibrant
- bustling
- meticulous, meticulously
- commendable
- gamechanger, game-changer, gamechanging, game-changing (not "game changer" with a space)
- cutting-edge
- state-of-the-art
- groundbreaking
- transformative
- revolutionize / revolutionise (revolutionizes, revolutionized, revolutionizing, and the "s" spellings)
- holistic
- synergy, synergies
- paradigm
- dive into
- deep dive
- navigate the complexity / complexities / complexity... / navigate the landscape
- ever-evolving
- fast-paced
- underscore (underscores, underscored, underscoring)
- showcase (showcases, showcased, showcasing)
- boast, boasts (not "boasting")
- myriad
- plethora
- treasure trove
- embark (embarks, embarked, embarking)
- supercharge (supercharges, supercharged, supercharging)
- world-class
- best-in-class
- next-level
- unparalleled
- unwavering
- profound, profoundly
- ultimate (not "ultimately")
- endless possibilities
- brighter tomorrow
- beacon
<!-- stock-list:end -->

- **`--allow`:** words the user lists (and capitalised names the source itself contains, such as a company called Harness) may stay. **Observed behaviour:** this exemption is applied only to the writers' sentence check and prompt (`spec.stock_hits(text, allow)`). The `lex_stock` *score* itself calls `stock_hits(text)` without it, so an allowed word still lowers `lex_stock`. A single failing parameter is absorbed by the default tolerance of 1, but it is worth knowing.

### `lex_phrase`: no chatbot or announcing phrases

*"The text has no chatbot, filler or announcing phrases such as 'let me know', 'it's worth noting' or 'in this article we'."*

- **Counts:** matches of `PHRASE_RX` (35 alternatives) plus sentence-opening transitions.
- **Source:** humanizer #20 and #28, stop-slop.

Phrases:

<!-- phrase-list:start -->
- i hope this email / message / helps / finds ... (to the end of the clause)
- hope that helps
- let me know if
- feel free to
- don't hesitate to, do not hesitate to
- happy to help
- happy to assist, more than happy to assist
- great question
- as an ai
- here's the thing
- let me break this down, let me break it down
- let's dive in
- in this article we, in this article, we
- without further ado
- it's / it is important / worth (to) note / noting / remember / mention...
- it should be noted
- you've got this
- thank you so much for reaching out
- sincerely apologize, sincerely apologise
- any inconvenience
- we truly value
- reach out
- circle back
- in today's fast-paced / digital / modern / ever-changing ... (to the next comma or full stop)
- at the end of the day
- i am writing to express
- i'm thrilled to
- we are thrilled / excited / delighted to
- i'm excited to
- moving forward
- in conclusion
- in summary
- to sum up
- the key takeaway
<!-- phrase-list:end -->

Padding transitions: a sentence that **opens** with one of `moreover`, `furthermore`, `additionally`, `in addition`, `notably`, `importantly`, `ultimately`, `overall`, `indeed`, `essentially`, `interestingly` followed by a comma counts as a hit (`TRANSITION_RX`).

**Observed behaviour.** These patterns use a straight apostrophe. `"It’s worth noting"` with a curly apostrophe is **not** matched, while `"It's worth noting"` is. The same applies to `negpar_rx`. Candidates are straightened by `spec.normalize`, but the *input's* baseline scoring uses its raw characters, and the judged twins (`meta`, `chatbot`, `negpar`) are what catch curly-quote phrasings.

### `negpar_rx`: no "not X but Y" (pattern version)

*"The text has no 'not just X, but Y' or 'it's not X, it's Y' construction."*

- **Counts:** matches of `NEGPAR_RX`, which has two shapes:
  1. a copula negation such as `it's / it is / it isn't / this is / that's / isn't / is not / wasn't / aren't / are not`, then an optional `just / only / merely / simply`, up to 60 characters, then `but`, `it's`, `it is` or `rather`;
  2. `not just / not only / not merely` followed within 70 characters by `but`, `it's` or `also`.
- **Example hit:** `isn't just a technical upgrade — it's`.
- **Source:** stop-slop, humanizer #9.
- **Twin:** the judged `negpar` asks the same thing of Jev, which generalises beyond the pattern.

### Not a parameter, but related: `FILLER_RX`

`spec.FILLER_RX` (really, very, truly, incredibly, extremely, absolutely, literally, totally, highly, deeply, genuinely, fundamentally, remarkably, exceptionally, effortless(ly), profoundly, significantly) is **not** used for scoring. The `filler` parameter is judged by Jev. The list is used only when measuring how much of the original's substance a rewrite keeps: slop words are removed from both texts first, so deleting them is not penalised (`spec.content_words`).
