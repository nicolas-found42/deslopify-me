# Edit an academic paper without touching citations

The end result: an edited paper whose quotations, citations, references, tables and numbers are unchanged, with every claim and qualification kept.

This guide assumes [protected material](../learn/units.md#protected-material), [the meaning audit](../learn/tries.md#the-meaning-audit) and [profiles](../learn/profiles.md).

## Edit the paper

```sh
deslop paper.md -o edited.md --profile academic
```

The academic profile keeps the implied audience of the paper and checks protected citations, quotations and numbers. The judge considers whether specialized vocabulary fits the context.

## Check the result offline

```sh
deslop edited.md --check-against paper.md
```

[`--check-against`](../reference/cli.md#--check-against) re-runs the exact checks on [protected material](../learn/units.md#protected-material) without API calls. See [Check an edit offline](check-an-edit-offline.md).

## Review what deslopify-me cannot prove

The recognizer has [limits](../learn/units.md#protected-material), and a matching number can still describe a different group or unit. Read every changed sentence of a consequential paper. The [report](../reference/run-folder.md#report.md) lists the audit's evidence for each.
