# Edit an academic paper without touching citations

The end result: an edited paper whose quotations, citations, references, tables and numbers are unchanged, with every claim and qualification kept.

This guide assumes [protected material](../learn/units.md#protected-material), [the meaning audit](../learn/tries.md#the-meaning-audit) and [profiles](../learn/profiles.md).

## Run with the academic profile

```sh
uv run deslop.py paper.md --profile academic -o edited.md --budget 0.50
```

[`--profile`](../reference/cli.md#--profile) `academic` gives the judge and writers scholarly context. It does not relax any parameter.

## Name the audience and the terms of art

```sh
uv run deslop.py paper.md --profile academic --audience "statistics researchers" --allow robust,significant -o edited.md
```

[`--audience`](../reference/cli.md#--audience) tells the judge who reads the paper, so field vocabulary is not flagged as jargon. [`--allow`](../reference/cli.md#--allow) keeps words a pattern would flag. In statistics, *robust* and *significant* have technical meanings.

## Check the result offline

```sh
uv run deslop.py edited.md --profile academic --check-against paper.md
```

[`--check-against`](../reference/cli.md#--check-against) re-runs the exact checks on [protected material](../learn/units.md#protected-material) without API calls. See [Check an edit offline](check-an-edit-offline.md).

## Review what deslopify-me cannot prove

The recognizer has [limits](../learn/units.md#protected-material), and a matching number can still describe a different group or unit. Read every changed sentence of a consequential paper. The [report](../reference/run-folder.md#report.md) lists the audit's evidence for each.

## The complete command

```sh
uv run deslop.py paper.md --profile academic --audience "statistics researchers" --allow robust,significant -o edited.md --budget 0.50 --time-limit 30m
```
