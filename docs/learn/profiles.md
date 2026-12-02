# Profiles and audience

## The problem

A pattern that is slop in a blog post can be correct elsewhere. Academic methods sections use the passive voice. A technical term can look like jargon. The judge needs the text's context, without that context switching rules off.

## Profiles

A **profile** gives the judge and the writers the context of the text. [`--profile`](../reference/cli.md#--profile) is `general` (the default) or `academic`. The academic profile adds scholarly editing instructions to every request.

A profile never exempts a parameter. Where a genre legitimately uses a pattern, the exemption is written into that parameter's "not a defect" criterion, and the judge applies it in context. Both profiles run the same parameters, the same [content gates](tries.md#the-content-gates) and the same [meaning audit](tries.md#the-meaning-audit).

## Audience

The **audience** is the intended reader. [`--audience`](../reference/cli.md#--audience) names it, such as "statistics researchers". The default, `source`, keeps the audience the text already implies. The audience guides which words count as plain.

## Allowed terms

An **allowed term** is a word that may stay although a pattern flags it. [`--allow`](../reference/cli.md#--allow) takes a comma-separated list. The term reaches the pattern finder, the judge and the writers' feedback. It permits the word in context. It does not permit a claim.

Next: [the writer team](writer-team.md).
