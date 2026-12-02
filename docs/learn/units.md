# Units and protected material

## The problem

A long text has many tells in many places. A writer asked to fix all of them at once rewrites too much, and a judge asked about all of it at once misses local defects. Some parts of a text, such as a quotation or a reference list, must not change at all.

## Units

A **unit** is a part of the document edited on its own. The splitter cuts the text at paragraph breaks into units of about 220 words ([`--unit-words`](../reference/cli.md#--unit-words)). A long paragraph splits at sentence ends. The separators between units are kept exactly, so the units rejoin into the same layout.


## Protected material

**Protected material** is text that must survive character for character, in the same order and the same number of times:

- quotations and block quotations;
- headings, pipe tables, code, links, URLs and email addresses;
- citations, footnotes and reference sections.

Every number in the editable text must survive too, in order, with its sign, unit, currency and decimals. A detected name cannot disappear, and a new name cannot appear. A unit may drop a name only when the document keeps it elsewhere.

The recognizer covers common Markdown and citation forms. It is not a complete Markdown, Word, PDF or APA parser.

## Frozen units

A **frozen unit** is one that holds only protected material, such as a code block or a reference list. It is copied into the result unchanged and is never scored. A document with nothing but frozen units is returned unchanged.

::: aside A unit is not the scope of every parameter
Openings, endings, repeated openers and cross-paragraph patterns belong to the whole document. Those parameters see the whole document in a final check, and [`paragraph_uniformity`](../reference/parameters.md#paragraph_uniformity) and [`positive_skew`](../reference/parameters.md#positive_skew) see it during the search too.
:::

Next: [tries](tries.md), the edits a unit tests.
