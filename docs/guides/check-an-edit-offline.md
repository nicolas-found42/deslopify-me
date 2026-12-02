# Check an edit offline

The end result: a JSON report on whether an edited file kept the original's protected material and numbers, with no API call and no key.

This guide assumes [protected material](../learn/units.md#protected-material) and [the content gates](../learn/tries.md#the-content-gates).

## Run the check

```sh
uv run deslop.py edited.md --check-against original.md
```

[`--check-against`](../reference/cli.md#--check-against) runs the content gates on `edited.md` against `original.md`. Add [`--profile`](../reference/cli.md#--profile) `academic` for a paper.

## Read the result

Here the edit changed 0.9% to 1.9% and dropped the citation `(Smith, 2024)`:

```json
{
  "deterministic_checks_passed": false,
  "problems": [
    "missing or changed protected material (citation). Preserve it character for character and keep every occurrence",
    "missing numbers from the original: 0.9%. Keep every number",
    "numbers that are not in the original: 1.9%. Add no numbers"
  ],
  "semantic_review_required": true,
  "scope": "Exact protected material, numeric occurrences, detected names, and structure; not proof of factual equivalence."
}
```

The [exit statuses](../reference/cli.md#--check-against) say whether the checks passed. `semantic_review_required` stays true whenever the texts differ, because [the content gates](../learn/tries.md#the-content-gates) cannot prove the meaning is the same. Run the edit through deslopify-me, or read it, for that.

## Use it in a script

```sh
uv run deslop.py edited.md --check-against original.md > check.json || echo "protected material changed"
```
