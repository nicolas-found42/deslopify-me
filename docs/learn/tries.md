# Tries

## The problem

Most edits a cheap writer proposes are wrong in some way: they change a number, drop a hedge, or repeat the text unchanged. Scoring every one on 31 parameters would cost more than the edits. Bad edits must fail early and cheaply.

## A try

A **try** is one writer call that proposes a new text for one unit. Each try has:

- a **parent**, the text it starts from: the unit's own text at first, then a text that did well earlier;
- a **focus**, one kind of edit, such as *cut filler*, *plain words* or *restore* (put back a lost fact);
- a writer and a temperature.

Half the tries are guided by the judge. They name the parent's most fixable failing parameters and show a sibling text that does better on them.

## Sentence-level tries

Most of a text is usually fine. A writer asked to fix the whole text rewrites too much, or returns it unchanged. So each round, some tries edit one sentence, chained from the judge's earlier answers:

- **Triage.** The judge says which sentence carries which failing parameter's defect.
- **One sentence.** A writer rewrites only a flagged sentence, and code splices it back into the text. A writer may reply DELETE to remove a sentence that states nothing.
- **Pick variant.** Code builds edits of a flagged sentence: without its opening transition, its concession clause, its trailing commentary or its intensifiers, with plain words for stock ones, or deleted. The judge says which edits keep every claim, and which reads plainest. Code takes the plainest of those. No writer is called.
- **Recombine.** Code lines up the sentences of a unit's best texts. The judge says which version of each sentence carries fewer defects, and code assembles the least flagged version of each.

These steps decide what to try, never what to accept. Every text they build still passes the content gates, the meaning audit and scoring.

## The stages of a try

Open **Writers at work** to follow a try. First, a writer or the app prepares the proposed text. Next, the app checks the content gates. The judge checks the meaning before it scores the parameters. If a try stops, its row shows the reason. Open **Try progress** to see how many tries reached each stage across the run.

## The content gates

The **content gates** are exact checks in code. They reject a try that changed [protected material](units.md#protected-material), lost or added a number, or broke the structure. They cost nothing. Passing them does not prove the meaning is the same: only the meaning audit checks that.

A try that fails the gates gets one repair: the writer is asked again with the broken rules listed. A try that still fails is rejected.

A try identical to its parent, or to an earlier try, is a **duplicate** and is rejected too.

A one-sentence or pick-variant try is **screened** first. The judge is asked whether the flagged defect is gone and whether the sentence's claim is kept. A try that clearly fails either is dropped before the full audit and scoring, which cost far more.

## The meaning audit

The **meaning audit** asks the judge whether the try still says what the source says, passage by passage, in both directions:

- every source passage keeps its claims, conditions, certainty, attribution and quantities;
- every passage of the try is supported by the source;
- relationships across passages, the document's scope, and each citation stay the same.

Every audit question must reach 0.55. A lower answer rejects the try; below 0.30 it reads as "not preserved", and between the two as "uncertain". A missing or invalid answer rejects it too.

::: aside What a try may drop
Some wording carries no claim. The audit is told which stock wording it found in each source sentence: stock words, padding transitions, intensifiers and "not merely X; rather Y" frames. Dropping that wording does not count as an omission, but every claim it decorates must stay.

An assistant's framing ("Certainly! Here is…") carries no claim either.

A whole source sentence may be dropped when it says nothing a reader could check or act on, such as "The future of work is bright". The judge answers two questions about each source sentence without a number: is it content-free, and could it be deleted without losing anything the rest of the text does not say? The sentence may go only when the first reaches 0.70 and the second 0.50. A claim wrapped in hype ("training played a pivotal role") fails the second, so it stays.
:::

After a rejection, the judge also finds what was lost. Code cuts the failing source sentence into clauses and asks, one round at a time, which clause the edit no longer says. The next writers are told that clause, in quotes.

The audit's weakest answer is the score of [`faithful`](../reference/parameters.md#faithful). No style improvement can make up for a meaning failure.

## Scoring

A try that keeps its meaning is scored on every parameter. Its result is the number of parameters it fails and how far below their floors they are.

## Where tries end

Each try ends in one place: a writer error, the gates, a duplicate, the screen, the meaning audit, or scored. A pick-variant or recombine try with nothing to offer ends as no variant. The run report counts them as **where the tries ended**. A run where most tries end as duplicates or meaning failures has a conflict between what the parameters ask and what the meaning allows. [Find out why a run did not pass](../guides/why-a-run-did-not-pass.md) reads these counts.

Next: [the search](search.md), which turns tries into a best text.
