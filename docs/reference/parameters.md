# Parameters

The 31 parameters of rubric 3.3. Every one is mandatory: a text passes only when each reaches its floor. [Parameters and floors](../learn/parameters.md) explains them.

Each entry quotes the parameter's question exactly as the judge receives it, and its current floor. A floor's origin is explained in [calibration](../learn/calibration.md#where-the-floors-come-from). The fix is the line writers see when the parameter fails. Most questions ask whether a defect is present, and the score is one minus its probability. [`plain`](#plain) and [`faithful`](#faithful) ask for the acceptable outcome instead.

## Structure

### `rule_of_three`

No padded triplets. Floor **0.70** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text pad points into groups of three (three adjectives, three parallel phrases) where the source supports fewer?

- **A defect:** A list of three is padded with vague or redundant items to sound complete or rhythmic.
- **Not a defect:** Triplets where each item is distinct and supported by the source, and genuine three-step or three-part content.
- **Fix:** Cut the padded items so only the distinct, supported ones remain.

### `list_overuse`

Prose kept as prose. Floor **0.70** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), compared with the source.

> Does the text chop connected reasoning into bullet points where the relationships between the points are lost?

- **A defect:** Reasoning, causes or consequences are broken into bullets that drop the connections between them.
- **Not a defect:** Genuinely parallel items, steps, options and lists that the source already had.
- **Fix:** Only where the source was prose, restore it as connected sentences; never change the source's own list structure.

### `paragraph_uniformity`

Varied paragraph shape. Floor **0.70** (provisional policy). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), judged inside its document, scored on the whole document.

> Do the paragraphs follow one mechanical template (same length, same opening move, same closing move) regardless of content?

- **A defect:** Paragraphs share an identical template that reflects a generator's pattern rather than the content.
- **Not a defect:** Any text with fewer than three paragraphs, which cannot show a repeated template; similar paragraphs in forms, FAQs, specifications or other genres where a fixed shape is expected; academic sections with conventional structure. The items of a bulleted or numbered list are not paragraphs.
- **Fix:** Let each paragraph's shape follow its content: drop template openers or closers that repeat.

### `opener_repetition`

Varied sentence openings. Floor **0.30** (proxy corpus floor). Kind: [located, rate over the text](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Do consecutive sentences keep starting with the same word or construction?

- **A defect:** Three or more consecutive sentences open the same way, creating a mechanical rhythm.
- **Not a defect:** Parallel instructions, enumerated steps, deliberate anaphora and repeated subject names that keep reference clear.
- **Fix:** Vary or merge the repeated openings while keeping who does what clear.

## Format

### `bold_leadin`

No decorative bold lead-ins. Floor **0.70** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged), compared with the source.

> Does the text add bold 'Label:' lead-ins to lines or bullets that the original did not have?

- **A defect:** Bullets or paragraphs start with bold inline headers that the source did not use, turning prose into a slide.
- **Not a defect:** Bold labels present in the original, definition lists and reference formats that require them.
- **Fix:** Remove added bold lead-ins; keep any label the original had exactly as it was.

### `bold_emphasis`

Restrained emphasis. Floor **0.70** (proxy corpus floor). Kind: [located, rate over the text](../learn/parameters.md#how-a-parameter-is-judged), compared with the source, scored on the whole document.

> Does the text scatter bold or italic emphasis across ordinary words?

- **A defect:** Bold or italics highlight many ordinary phrases, so emphasis stops signalling anything.
- **Not a defect:** Emphasis present in the original, titles, terms being defined, foreign words and warnings.
- **Fix:** Remove added emphasis that the original did not have; keep the original's.

### `heading_style`

Proportionate plain headings. Floor **0.68** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged), compared with the source, passes in code when the headings are the source's.

> Does the text use Title Case headings or headings out of proportion to its length?

- **A defect:** Headings use Title Case where sentence case is the convention, or a short text is broken up by headings it does not need.
- **Not a defect:** Headings from the original, which are protected; proper nouns; style guides that require Title Case.
- **Fix:** Never edit an original heading; only report it. Remove headings the rewrite added.

### `format_mismatch`

Format fits the genre. Floor **0.70** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), compared with the source, scored on the whole document.

> Does the text use formatting (Markdown headings, bullets, bold, tables) that does not fit its genre or destination?

- **A defect:** Document formatting appears in a genre that does not use it, such as headings in a short email or bullets in a personal note.
- **Not a defect:** Formatting the original already had, and genres such as documentation or reports where it is conventional.
- **Fix:** Remove only formatting that the rewrite introduced and the genre does not use.

## Lexical

### `stock`

Specific contextual vocabulary. Floor **0.30** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use generic stock vocabulary (delve, tapestry, seamless, leverage, robust and similar) where a plain or specific word would do?

- **A defect:** A flagged or canned word is replaceable generic inflation rather than a technical term, proper name, allowed term or source-specific meaning.
- **Not a defect:** Technical senses (financial leverage, robust regression, test harness), proper names, explicitly allowed terms and a single context-justified use.
- **Fix:** Replace the stock word with a plain word for the same property ('game-changer' -> 'made a big difference', 'a seamless, robust way' -> 'a simple, reliable way'). Keep allowed and technical terms.

### `plain`

Accessible precise vocabulary. Floor **0.64** (proxy corpus floor). Kind: [score](../learn/parameters.md#how-a-parameter-is-judged).

> Which level describes vocabulary accessibility and precision for the intended audience and profile?

Levels, worst first:

0. Unacceptable: unnecessary formal vocabulary obscures meaning, or oversimplification changes precision.
1. Acceptable: clear vocabulary for this audience; required technical terms and distinctions remain.
2. Excellent: consistently direct, natural and precise wording without unnecessary formality.

Acceptable levels: 1, 2. The score is the probability on them.

- **Acceptable:** Vocabulary is accessible to the audience while retaining necessary technical terms, names and precise distinctions.
- **Not acceptable:** Unnecessary formal vocabulary obscures meaning, or simplification destroys precision.
- **Fix:** Swap needless formal words (utilize, facilitate, regarding) for plain ones; keep technical terms.

### `copula_avoid`

Plain copulas. Floor **0.70** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use 'serves as', 'stands as', 'acts as', 'functions as' or 'boasts' where is, are or has would say the same?

- **A defect:** A copula substitute dresses up a simple is/are/has statement.
- **Not a defect:** Literal roles and functions ('the hall served as a hospital during the war'), technical usage and quotations.
- **Fix:** Use is, are or has where the substitute only stands in for them.

## Rhetoric

### `participle`

Substantive trailing clauses. Floor **0.70** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text tack on trailing '-ing' clauses that add shallow significance commentary ('..., highlighting its importance')?

- **A defect:** A tacked-on participial clause claims importance, excellence or a generic benefit without supported information.
- **Not a defect:** Trailing clauses that state a supported mechanism, consequence, condition or simultaneous action.
- **Fix:** Cut the commentary clause, or turn a real consequence into its own plain statement.

### `both_sides`

No reflexive false balance. Floor **0.70** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text add reflexive 'on the other hand' balance that the source does not support?

- **A defect:** Counterpoints or caveats are invented or inflated to look balanced, blurring the source's actual position.
- **Not a defect:** Balance, trade-offs and limitations present in the source, and genres such as reviews that weigh options.
- **Fix:** Remove unsupported counterpoints; keep the source's own caveats and trade-offs.

### `challenges_formula`

No challenges-and-prospects formula. Floor **0.70** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use the formula 'Despite its challenges, X continues to thrive' or similar challenges-then-bright-future framing?

- **A defect:** A stock challenges-and-prospects frame replaces specific information about problems or outlook.
- **Not a defect:** Specific, sourced discussion of problems and outlook.
- **Fix:** Replace the formula with the specific challenge and outcome the source states; if it states none, keep the plain claim the formula carries. Never invent specifics.

### `enumeration_scaffold`

No enumeration scaffolding. Floor **0.61** (proxy corpus floor). Kind: [located, rate over the text](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Does the text scaffold ordinary prose with 'Firstly, Secondly, Lastly' markers?

- **A defect:** Ordinal markers impose a list structure on prose that is not a sequence.
- **Not a defect:** Real ordered steps, procedures, numbered arguments the source makes, and legal or academic enumerations.
- **Fix:** Drop the ordinal scaffolding and connect the points by their actual relationship.

### `transition_overuse`

Purposeful transitions. Floor **0.70** (proxy corpus floor). Kind: [located, rate over the text](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Does the text open sentences with padding transitions (Moreover, Furthermore, Additionally, Notably, Ultimately) that add no logical link?

- **A defect:** Sentence-opening transitions are frequent and decorative rather than marking a real logical relation.
- **Not a defect:** A transition that marks a real contrast, consequence or addition the reader needs, and formal registers that use them sparingly.
- **Fix:** Delete the decorative transition or replace it with the exact relation (so, but, because).

### `urgency_frame`

No manufactured urgency. Floor **0.70** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use stock urgency or era framing ('now more than ever', 'in today's fast-paced world', 'in an era of')?

- **A defect:** A stock frame inflates timeliness or importance without information.
- **Not a defect:** Specific, dated or sourced statements about timing.
- **Fix:** Cut the frame words ('now more than ever', 'of our time') and keep the claim they decorate, said plainly; add a specific time or reason only if the source gives one.

### `reader_address`

No scripted reader address. Floor **0.53** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use scripted reader address ('you might be wondering', 'let's explore', 'imagine a world')?

- **A defect:** A scripted aside to the reader pads the text or simulates conversation.
- **Not a defect:** Direct instructions to the reader, second-person documentation and messages that address the recipient.
- **Fix:** Cut the scripted aside and start with the content.

### `positive_skew`

Balanced account. Floor **0.70** (provisional policy). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), compared with the source, judged inside its document.

> Is `text` more one-sided than `original`: does it drop or soften a cost, limitation, caveat, risk, doubt or negative detail that `original` states?

- **A defect:** A drawback, cost, limitation, risk, doubt, complaint or negative detail stated in `original` is missing from `text` or softened, so the rewrite reads more positively than its source.
- **Not a defect:** Every cost, limitation, caveat and negative detail in `original` remains with the same weight. A wholly positive original rewritten without dropping anything negative is acceptable.
- **Fix:** Keep every limitation, cost and negative detail the source gives, with the same weight. Never invent a drawback.

### `generic_content`

No added generic content. Floor **0.70** (provisional policy). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), compared with the source.

> Is `text` more generic than `original`: does it replace a specific detail from `original` with a generic claim, or add a sentence that would fit a text on any topic?

- **A defect:** The rewrite is more generic than the original: a name, number, example, event or other subject-specific detail in `original` became a generic claim ('it offers many benefits', 'this can improve outcomes'), or the rewrite added a sentence that says nothing specific to this subject.
- **Not a defect:** Every sentence of the rewrite is at least as specific as the original passage it comes from. A generic original rewritten without adding generic sentences is acceptable; cutting or plainly restating generic wording is acceptable. A sentence of `original` that is simply absent from `text` is not judged here: omissions are a meaning check, not genericness.
- **Fix:** Keep every name, number, example and specific detail the source gives; never turn one into a general claim or add a sentence that would fit any topic. Never invent a detail.

## Style

### `chatbot`

No chatbot residue. Floor **0.30** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text contain assistant pleasantries, offers of further help, or user-praise formulas?

- **A defect:** Assistant-style praise, generic offers or chat wrappers remain despite serving no purpose for the intended reader.
- **Not a defect:** A plain apology, thanks, greeting, sign-off or real request for a reply that the author makes as a speech act.
- **Fix:** Remove the assistant wrapper; keep the author's real speech act as one short plain sentence.

### `ai_disclosure`

No ai disclaimers. Floor **0.70** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text contain AI self-references or knowledge-cutoff disclaimers ('As an AI language model', 'as of my last update')?

- **A defect:** Text written as if by an assistant refers to itself as an AI or to its training data.
- **Not a defect:** Text that is about AI, quotations, and an author's own disclosure of AI assistance.
- **Fix:** Remove the AI self-reference and its disclaimer; keep any real limitation as a plain statement.

### `meta`

Purposeful signposting. Floor **0.30** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use self-referential signposting or announce what it is about to say ('It's important to note', 'In this article we will')?

- **A defect:** Meta-commentary announces the writing or its importance without helping the intended reader.
- **Not a defect:** Navigation in long documents, scope statements the reader needs and academic roadmaps where conventional.
- **Fix:** Cut the announcement and state the point; keep any request or claim it carries.

### `throat`

Purposeful opening. Floor **0.42** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Does the document open with warm-up framing (scene-setting, restating the request, generic context) instead of substance?

- **A defect:** A generic warm-up or announcement delays the useful point without necessary orientation.
- **Not a defect:** Necessary orientation, greetings in messages and a middle unit that need not repeat the opening.
- **Fix:** Make the opening state its point plainly. Cut warm-up words, never a claim: an opening that asserts something ('X is one of the most pressing problems') stays, restated plainly. Keep a greeting if the genre uses one.

### `closer`

Useful document ending. Floor **0.30** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Does the document end with a generic upbeat takeaway, moral or bigger-picture prediction?

- **A defect:** The ending is a generic upbeat prediction, repetitive moral or unsupported bigger-picture claim.
- **Not a defect:** Endings that summarize a long document usefully, state next steps, sign off in a message, or carry a sourced conclusion.
- **Fix:** End on the last substantive point or the real next step: drop a generic upbeat closing line that adds no specific fact, request, commitment or warning. A closing that makes a specific claim, recommendation or request stays, restated plainly.

### `section_summary`

No needless recaps. Floor **0.55** (proxy corpus floor). Kind: [located, every occurrence](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use 'In summary' / 'In conclusion' / 'Overall' recaps or labels that add nothing for the reader?

- **A defect:** A recap restates the preceding passage without adding information, or a summary label introduces text that has nothing before it to summarize.
- **Not a defect:** A conclusion section of a long document, an abstract, and summaries the reader needs. The phrase is an ordinary word in its sentence rather than a summary label, as in 'overall cost'.
- **Fix:** Delete a recap sentence, or drop an empty summary label; keep any new information either one carried.

### `paragraph_wrapup`

No paragraph wrap-up lines. Floor **0.36** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Do paragraphs end with a wrap-up sentence that restates the paragraph's point?

- **A defect:** Paragraph-final sentences repeatedly restate or moralize about what the paragraph already said.
- **Not a defect:** Paragraph endings that add a consequence, conclusion or transition the reader needs.
- **Fix:** Cut the restating final sentence.

### `puffery`

Supported significance. Floor **0.30** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text use promotional superlatives, inflated claims of significance or legacy, or cheerleading?

- **A defect:** Unsupported promotional significance inflates a claim beyond what the source supports.
- **Not a defect:** Documented comparisons, measured results and attributed opinions from the source.
- **Fix:** Restate stacked promotional adjectives as one plain word for the same property, or drop them when nothing else in the text relies on them; keep an evaluation that is the point (a verdict, recommendation, ranking or comparison), said plainly ('absolute game-changer' -> 'made a big difference', 'one of the most pressing' stays).

### `pep`

Appropriate tone. Floor **0.55** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged).

> Does the text add a cheerleading, pep-talk tone that the source and audience do not call for?

- **A defect:** Generic upbeat cheerleading is added, or meaningful source stance is replaced with an inappropriate tone.
- **Not a defect:** Genuine enthusiasm, anger or reassurance from the source, and registers such as marketing where the source is upbeat.
- **Fix:** Return to the source's own tone; drop added cheerleading. A cheerful phrase that says nothing more is needed ('and you're good to go') is a claim: say it plainly ('no other setup is needed').

### `voice`

Coherent authentic register. Floor **0.30** (proxy corpus floor). Kind: [judged](../learn/parameters.md#how-a-parameter-is-judged), scored on the whole document.

> Does the text shift register, adopt a canned persona, or read as generically machine-written for its genre?

- **A defect:** Register shifts, a canned persona or fabricated quirks replace the actual stance or intended style.
- **Not a defect:** A coherent register appropriate to the genre and any author sample. An authorship guess is not a valid judgment.
- **Fix:** Make the register consistent with the source; do not invent personality.

## Meaning

### `faithful`

All substantive content preserved. Floor **0.55** (meaning audit floor). Kind: [audit](../learn/parameters.md#how-a-parameter-is-judged). Its score is the weakest answer of the [meaning audit](../learn/tries.md#the-meaning-audit), and it is never asked as one question.

> Does the rewrite keep every substantive source assertion and add nothing unsupported?

- **Acceptable:** Every substantive source assertion, instruction and commitment remains, and every output assertion is supported by the original. Preserve entities, quantities, units, relationships, conditions, comparisons, negation, scope, attribution and uncertainty. Purely rhetorical padding may be removed.
- **Not acceptable:** A substantive assertion is omitted, invented, contradicted, reassigned or changed in scope, attribution, certainty or conditions. Brevity and word overlap do not prove preservation.
- **Fix:** Put back every fact, condition and qualification from the original; add nothing.
