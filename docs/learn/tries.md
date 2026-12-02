# Tries

## The problem

Most edits a cheap writer proposes are wrong in some way: they change a number, drop a hedge, or repeat the text unchanged. Scoring every one on 31 parameters would cost more than the edits. Bad edits must fail early and cheaply.

## A try

A **try** is one writer call that proposes a new text for one unit. Each try has:

- a **parent**, the text it starts from: the unit's own text at first, then a text that did well earlier;
- a **focus**, one kind of edit, such as *cut filler*, *plain words* or *restore* (put back a lost fact);
- a writer and a temperature.

Half the tries are guided by the judge. They name the parent's most fixable failing parameters and show a sibling text that does better on them.

A try passes four stages in order. It stops at the first one it fails. The run screen draws each try as a lane: `write`, `gates`, `meaning`, `score`, with ✘ where a rejected try stopped.

## The content gates

The **content gates** are exact checks in code. They reject a try that changed [protected material](units.md#protected-material), lost or added a number, or broke the structure. They cost nothing. Passing them does not prove the meaning is the same: only the meaning audit checks that.

A try that fails the gates gets one repair: the writer is asked again with the broken rules listed. A try that still fails is rejected.

A try identical to its parent, or to an earlier try, is a **duplicate** and is rejected too.

## The meaning audit

The **meaning audit** asks the judge whether the try still says what the source says, passage by passage, in both directions:

- every source passage keeps its claims, conditions, certainty, attribution and quantities;
- every passage of the try is supported by the source;
- relationships across passages, the document's scope, and each citation stay the same.

Every audit question must reach 0.55. A lower answer rejects the try; below 0.30 it reads as "not preserved", and between the two as "uncertain". A missing or invalid answer rejects it too.

::: aside What a try may drop
Some wording carries no claim. The audit is told which stock wording it found in each source sentence: stock words, padding transitions, intensifiers and "not merely X; rather Y" frames. Dropping that wording does not count as an omission, but every claim it decorates must stay.

An assistant's framing ("Certainly! Here is…") carries no claim either. The judge may also mark a closing line as generic aspiration. At 0.70 confidence or more, that line may be dropped.
:::

The audit's weakest answer is the score of [`faithful`](../reference/parameters.md#faithful). No style improvement can make up for a meaning failure.

## Scoring

A try that keeps its meaning is scored on every parameter. Its result is the number of parameters it fails and how far below their floors they are.

## Where tries end

Each try ends in one place: a writer error, the gates, a duplicate, the meaning audit, or scored. The run report counts them as **where the tries ended**. A run where most tries end as duplicates or meaning failures has a conflict between what the parameters ask and what the meaning allows. [Find out why a run did not pass](../guides/why-a-run-did-not-pass.md) reads these counts.

Next: [the search](search.md), which turns tries into a best text.
