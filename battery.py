"""The slop battery: the parameters a deslopified text is graded on.

Each `q` is a statement that is true of a text free of the pattern, so a high score is good. Three kinds:
  "jev"       a TypeSafe Noul: the probability that the statement is true of `text`
  "score"     a TypeSafe Score over ordered `levels` (worst first), normalised to 0..1
  "computed"  scored in code from the text (spec.COMPUTED)
  "gate"      scored by the engine against the unit's source text (`faithful`: a Jev question on the pair, engine.FAITHFUL_QUESTION)
`threshold` is the score a text must reach for the parameter to pass; it comes from the screening in lab_slop.py (the 10th percentile of the
scores plain, human-style texts get, clamped to 0.5-0.8). Computed parameters are exact, so they pass at 0.8 (they score 1.0 or below 0.8).
Advisory parameters (`required` False) are scored and shown, but do not block the stop rule.
"""
from __future__ import annotations

import json
from dataclasses import asdict, dataclass
from pathlib import Path

DEFAULT_THRESHOLD = 0.80
BATTERY_FILE = Path(__file__).parent / "battery_deslop.json"


@dataclass(frozen=True)
class Param:
    id: str
    group: str  # "style" | "structure" | "lexical" (a label for the report)
    label: str  # short, for the report and the TUI
    q: str  # the statement: what Jev is asked (Noul) and what the writers are shown when it fails
    source: str  # the GitHub rule set it comes from, and the lab evidence behind the phrasing and threshold
    required: bool = True
    kind: str = "jev"  # "jev" | "score" | "computed" | "gate"
    levels: tuple = ()  # Score only: ordered level descriptions, worst first
    score_q: str = ""  # Score only: the question sent to Jev (q stays the plain statement shown to writers)
    threshold: float | None = None  # None = DEFAULT_THRESHOLD


BATTERY: list[Param] = []
BY_ID: dict[str, Param] = {}


def use(params: list[Param]) -> None:
    """Swap the active battery in place (modules hold references to BATTERY / BY_ID)."""
    BATTERY[:] = params
    BY_ID.clear()
    BY_ID.update({p.id: p for p in params})


def threshold_of(p: Param, default: float = DEFAULT_THRESHOLD) -> float:
    return p.threshold if p.threshold is not None else default


def required() -> list[Param]:
    return [p for p in BATTERY if p.required]


def load(path: str | Path = BATTERY_FILE) -> list[Param]:
    return [Param(**{**d, "levels": tuple(d.get("levels", ()))}) for d in json.loads(Path(path).read_text())["parameters"]]


def dump(path: str | Path, params: list[Param], meta: dict | None = None) -> None:
    Path(path).write_text(json.dumps({"meta": meta or {}, "parameters": [asdict(p) for p in params]}, indent=1, ensure_ascii=False))


if BATTERY_FILE.exists():
    use(load(BATTERY_FILE))
