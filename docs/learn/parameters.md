# Parameters and floors

## The problem

"Does this sound like AI?" is not a question a judge answers well. It mixes vocabulary, structure, tone and formatting into one verdict, and a writer cannot act on it.

## Parameters

A **parameter** is one tell, asked as one question. [`stock`](../reference/parameters.md#stock) asks about stock vocabulary. [`throat`](../reference/parameters.md#throat) asks whether the opening warms up instead of saying something. [`faithful`](../reference/parameters.md#faithful) asks whether the meaning survived.

There are 31 parameters, in six groups: structure, format, lexical, rhetoric, style and meaning. [Reference: parameters](../reference/parameters.md) lists them all.

Most questions ask whether a defect is present. The score is one minus the probability of the defect, so a high score is good.

## Floors

A **floor** is the lowest score a parameter accepts. Every parameter has its own floor, between 0.30 and 0.70. A text passes a parameter when its score is at or above the floor.

Every parameter is mandatory. A text that passes 30 parameters and fails one does not pass. No average, tolerance or profile excuses a failure.

## The battery

The **battery** is the versioned file that holds every parameter's question, floor and scope: `battery_deslop.json`. Code refuses a battery that is missing a parameter or a floor. Changing a floor means a new battery version, never a command-line override.

## How a parameter is judged

Parameters come in four kinds:

| kind | how it is judged | example |
|---|---|---|
| judged | Jev answers the question about the whole text | [`throat`](../reference/parameters.md#throat) |
| located | a pattern finds each match, and Jev judges each one in context | [`stock`](../reference/parameters.md#stock) |
| score | Jev places the text on three described levels | [`plain`](../reference/parameters.md#plain) |
| audit | the meaning audit, taught with [tries](tries.md) | [`faithful`](../reference/parameters.md#faithful) |

A located parameter scores its worst occurrence, so one real defect cannot hide among clean ones. A pattern match is only a possible defect: a technical term or a quoted phrase can be fine, and Jev says so.

## What the judge sees

Most questions show Jev the rewrite alone. With the original beside it, Jev partly judged the original instead.

Seven parameters compare the rewrite with its source, because the source decides what counts as a defect:

- five ask whether the rewrite *added* formatting: [`bold_leadin`](../reference/parameters.md#bold_leadin), [`bold_emphasis`](../reference/parameters.md#bold_emphasis), [`heading_style`](../reference/parameters.md#heading_style), [`format_mismatch`](../reference/parameters.md#format_mismatch) and [`list_overuse`](../reference/parameters.md#list_overuse);
- [`generic_content`](../reference/parameters.md#generic_content) asks whether the rewrite is more generic than its source;
- [`positive_skew`](../reference/parameters.md#positive_skew) asks whether it is more one-sided.

::: aside Parameters decided in code
[`heading_style`](../reference/parameters.md#heading_style) is not asked when the rewrite's headings are exactly the source's. Code already checks that headings are unchanged, so it passes in code.
:::

::: aside Writers see the fix, not the score alone
Each parameter carries a fix line. A writer sees the score, the defect and the fix for every parameter the text fails. A parameter that passes by less than 0.05 is listed as fragile, so the writer does not break it.
:::

Next: [units and protected material](units.md), the parts of a text the search works on.
