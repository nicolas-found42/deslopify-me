# Keep a word the judge flags

The end result: a term of art, such as *robust* in statistics, stays in the text and no longer fails a parameter.

This guide assumes [allowed terms](../learn/profiles.md#allowed-terms) and [how a parameter is judged](../learn/parameters.md#how-a-parameter-is-judged).

## Find the word

The run screen and the [report](../reference/run-folder.md#report.md) name the located occurrences of failing parameters such as [`stock`](../reference/parameters.md#stock). A word that keeps coming back in the writers' edits, or that a writer cannot replace without changing the meaning, is one to allow.

## Allow it

```sh
uv run deslop.py analysis.md --allow robust,landscape
```

[`--allow`](../reference/cli.md#--allow) takes a comma-separated list. In the app, type the words into the **keep words** field.

The judge still decides each occurrence in context: an allowed word used as filler can still fail.

## Name the audience too

```sh
uv run deslop.py analysis.md --allow robust --audience "statistics researchers"
```

When many field terms are flagged, [`--audience`](../reference/cli.md#--audience) is the better fix: the judge then reads the text as its readers do.
