#!/usr/bin/env python3
"""Print the rubric 3.0 parameter table for docs/parameters/README.md from slop_candidates.py, its only home.

Run from the repository root: `uv run python docs/parameters/table.py`. tests/test_docs.py fails if the README copy drifts.
"""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from slop_candidates import CANDIDATES  # noqa: E402

GROUPS = ("structure", "format", "lexical", "rhetoric", "style", "meaning")
KIND = {("hybrid", "worst_occurrence"): "located, every occurrence", ("hybrid", "document_rate"): "located, rate over the text",
        ("jev", "global"): "judged", ("score", "global"): "3-level Score", ("gate", "global"): "preservation gate"}


def table() -> str:
    rows = ["| id | group | kind | question | fix shown to writers |", "|---|---|---|---|---|"]
    for group in GROUPS:
        for pid, c in CANDIDATES.items():
            if c["group"] == group:
                q = c["phrasings"][0].replace("|", "\\|")
                rows.append(f"| `{pid}` | {group} | {KIND[c['kind'], c['aggregate']]} | {q} | {c['fix'].replace('|', '/')} |")
    return "\n".join(rows)


if __name__ == "__main__":
    print(table())
