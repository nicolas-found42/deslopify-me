# Writers and the judge

## The problem

A model that judges its own rewrite favours it. A model asked to rewrite and to check meaning in one prompt trades one against the other. The edit and the judgment need different owners.

## Writers

A **writer** is a language model that proposes an edit. Writers are inexpensive models, and several work at once. A writer receives the current text, the defects it must fix, and an instruction for one kind of edit. It replies with a new text and one sentence on what it changed.

Writers never decide anything. Their text is a proposal. The [writer team](writer-team.md) page covers choosing them.

## The judge

The **judge** is TypeSafe Jev, a model that answers typed questions about a text. It does not write. Each question asks one thing, such as "Does the text use generic stock vocabulary where a plain word would do?", and Jev returns a probability.

deslopify-me sends typed questions to Jev through OpenRouter’s System One endpoint. The default judge is pinned to `typesafe/jev-1.14-20261014`. [`--jev-model`](../reference/cli.md#--jev-model) chooses another.

## Code decides

Code turns the judge's answers into pass or fail decisions. The next pages say which. These rules live in code, where tests cover them, not in a prompt.

::: aside Why a probability and not a grade
A Jev answer is the probability that a statement is true. A 0.5 means the judge is unsure, not that the text is half good. deslopify-me never averages these answers into a grade that could approve a text; see [the mean](acceptance.md#outcomes).
:::

Next: [parameters and floors](parameters.md), the measures the judge answers.
