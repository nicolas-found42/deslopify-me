# Units and protected material

## The problem

A long text has many tells in many places. A writer asked to fix all of them at once rewrites too much, and a judge asked about all of it at once misses local defects. Some parts of a text, such as a quotation or a reference list, must not change at all.

## Units

A **unit** is a part of the document edited on its own. The splitter cuts the text at paragraph breaks into units of about 220 words. A long paragraph splits at sentence ends. The separators between units are kept exactly, so the units rejoin into the same layout.


## Protected material

**Protected material** is text that must survive character for character, in the same order and the same number of times:

- Quotations, block quotes, headings, tables, citations, footnotes and reference sections.
- Markdown inline code, fenced and indented code blocks, links, images, reference definitions, bare URLs and email addresses.
- YAML frontmatter with opening and closing `---` at the start of a file and a first entry of the form `key: value`.
- Closed HTML comments and paired `<code>` or `<pre>` elements.
- Markdown math delimited by `$…$` or `$$…$$` when parsed as math.
- The explicit redaction markers `[REDACTED]` and `[NAME WITHHELD]`.

For nested material, Deslop keeps the outer source range. For example, the raw label, delimiters and destination of a link containing inline code stay together. Unmatched backticks, escaped dollar delimiters, prices, ordinary brackets and a standalone rule remain subject to the ordinary text and structure checks.

Both editing profiles apply these checks. Numeric occurrences keep their original representation and order, including signs, decimals, exponents, currencies, recognized unit symbols, range delimiters and comparison operators. For example, `8 mg`, `<5%` and `1–3 kg` keep those exact forms. The meaning audit checks that unchanged numbers and redactions still belong to the same claims or people. A detected name cannot disappear, and a new name cannot appear. A unit may drop a name only when the document keeps it elsewhere.

## Frozen units

A **frozen unit** is one that holds only protected material, such as a code block or a reference list. It is copied into the result unchanged and is never scored. A document with nothing but frozen units is returned unchanged.

::: aside A unit is not the scope of every parameter
Openings, endings, repeated openers and cross-paragraph patterns belong to the whole document. Those parameters see the whole document in a final check, and [`paragraph_uniformity`](../reference/parameters.md#paragraph_uniformity) and [`positive_skew`](../reference/parameters.md#positive_skew) see it during the search too.
:::

Next: [tries](tries.md), the edits a unit tests.
