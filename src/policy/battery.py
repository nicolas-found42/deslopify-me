"""Strict, versioned contract for the 31 mandatory editorial requirements.

Floors are explicit policy decisions until independently calibrated. Hybrid
detectors provide evidence to contextual judgments; they do not determine truth.
"""

from __future__ import annotations

import hashlib
import json
import math
from dataclasses import asdict, dataclass, field
from pathlib import Path

DEFAULT_THRESHOLD = 0.80  # compatibility only; loaded manifests require explicit floors
DEFAULT_JUDGE = "typesafe/jev-1.14-20261014"
SCHEMA_VERSION = 3
RUBRIC_VERSION = "3.3"
# Parameters the engine decides in code when the judge has nothing of the rewrite to judge (engine.score_detailed):
# heading_style passes when the rewrite's headings are exactly the source's, which the protected-span and structure checks require.
CODE_DECIDABLE = frozenset({"heading_style"})
BATTERY_FILE = Path(__file__).resolve().parent / "resources" / "battery_deslop.json"
EXPECTED_IDS = frozenset(
    (
        "ai_disclosure",
        "bold_emphasis",
        "bold_leadin",
        "both_sides",
        "challenges_formula",
        "chatbot",
        "closer",
        "copula_avoid",
        "enumeration_scaffold",
        "faithful",
        "format_mismatch",
        "generic_content",
        "heading_style",
        "list_overuse",
        "meta",
        "opener_repetition",
        "paragraph_uniformity",
        "paragraph_wrapup",
        "participle",
        "pep",
        "plain",
        "positive_skew",
        "puffery",
        "reader_address",
        "rule_of_three",
        "section_summary",
        "stock",
        "throat",
        "transition_overuse",
        "urgency_frame",
        "voice",
    )
)
KINDS = frozenset(("hybrid", "jev", "score", "gate"))
AGGREGATES = frozenset(("worst_occurrence", "document_rate", "global"))
SCOPES = frozenset(("unit", "document", "both"))
CALIBRATION_STATUSES = frozenset(("pending", "insufficient_data", "validated"))
SCORER_CONTEXT_FIELDS = (
    "model",
    "sdk_version",
    "prompt_version",
    "rubric_hash",
    "normalizer_version",
    "segmenter_version",
    "profile",
    "audience",
    "allow_hash",
    "unit_words",
    "semantic_audit_version",
    "semantic_floor",
    "evaluator_adapter",
    "evidence_origin",
)


@dataclass(frozen=True)
class Param:
    id: str
    group: str
    label: str
    q: str
    source: str
    required: bool = True
    kind: str = "jev"
    levels: tuple[str, ...] = ()
    score_q: str = ""
    threshold: float | None = None
    scope: str = "both"
    criteria: dict[str, str] = field(default_factory=dict)
    acceptable_levels: tuple[int, ...] = ()
    rubric_version: str = RUBRIC_VERSION
    calibration_status: str = "pending"
    floor_origin: str = "provisional_policy"
    calibration_context: dict[str, str] = field(default_factory=dict)
    fix: str = (
        ""  # the one-line repair instruction a writer sees when this parameter fails
    )
    aggregate: str = "global"  # how located candidates combine; see slop_candidates


BATTERY: list[Param] = []
BY_ID: dict[str, Param] = {}


def _nonempty(value) -> bool:
    return isinstance(value, str) and bool(value.strip())


def validate(params: list[Param], *, require_complete: bool = True) -> None:
    """Reject missing, duplicate, optional, malformed or unversioned requirements."""
    if not isinstance(params, (list, tuple)) or not params:
        raise ValueError("battery must be a nonempty list")
    ids = [p.id for p in params]
    if len(ids) != len(set(ids)):
        raise ValueError("battery has duplicate parameter IDs")
    if require_complete and set(ids) != EXPECTED_IDS:
        raise ValueError(
            f"battery IDs differ: missing={sorted(EXPECTED_IDS - set(ids))}, "
            f"unexpected={sorted(set(ids) - EXPECTED_IDS)}"
        )
    for p in params:
        for key in (
            "id",
            "group",
            "label",
            "q",
            "source",
            "rubric_version",
            "floor_origin",
            "fix",
        ):
            if not _nonempty(getattr(p, key)):
                raise ValueError(f"{p.id}: {key} must be nonempty")
        if p.required is not True:
            raise ValueError(f"{p.id}: every parameter must be mandatory")
        if p.kind not in KINDS or p.scope not in SCOPES:
            raise ValueError(f"{p.id}: invalid kind or scope")
        if p.aggregate not in AGGREGATES or (p.kind == "hybrid") != (
            p.aggregate != "global"
        ):
            raise ValueError(
                f"{p.id}: only hybrid parameters aggregate located candidates, and every hybrid must"
            )
        if isinstance(p.threshold, bool) or not isinstance(p.threshold, (int, float)):
            raise ValueError(f"{p.id}: explicit numeric floor required")
        if not math.isfinite(p.threshold) or not 0 < p.threshold <= 1:
            raise ValueError(f"{p.id}: floor must be finite and in (0, 1]")
        if not isinstance(p.criteria, dict) or set(p.criteria) != {"true", "false"}:
            raise ValueError(f"{p.id}: criteria must have exactly true and false")
        if not all(_nonempty(v) for v in p.criteria.values()):
            raise ValueError(f"{p.id}: both criteria must be nonempty")
        if p.criteria["true"].strip() == p.criteria["false"].strip():
            raise ValueError(
                f"{p.id}: acceptable and unacceptable criteria must differ"
            )
        if p.rubric_version != RUBRIC_VERSION:
            raise ValueError(f"{p.id}: unsupported rubric version")
        if p.calibration_status not in CALIBRATION_STATUSES:
            raise ValueError(f"{p.id}: invalid calibration status")
        if p.calibration_status == "validated" and not p.floor_origin.startswith(
            "calibration:"
        ):
            raise ValueError(f"{p.id}: validated floor requires calibration provenance")
        if not isinstance(p.calibration_context, dict):
            raise ValueError(f"{p.id}: calibration context must be an object")
        if p.calibration_status == "validated" and (
            set(p.calibration_context) != set(SCORER_CONTEXT_FIELDS)
            or not all(_nonempty(v) for v in p.calibration_context.values())
        ):
            raise ValueError(
                f"{p.id}: validated floor requires its complete scoring context"
            )
        if p.kind == "score":
            if (
                len(p.levels) < 2
                or not all(_nonempty(v) for v in p.levels)
                or not _nonempty(p.score_q)
            ):
                raise ValueError(
                    f"{p.id}: Score requires ordered levels and a question"
                )
            if (
                not p.acceptable_levels
                or len(set(p.acceptable_levels)) != len(p.acceptable_levels)
                or any(
                    type(i) is not int or not 0 <= i < len(p.levels)
                    for i in p.acceptable_levels
                )
            ):
                raise ValueError(
                    f"{p.id}: explicit, unique acceptable Score levels required"
                )
            if len(p.acceptable_levels) == len(p.levels):
                raise ValueError(
                    f"{p.id}: at least one Score level must be unacceptable"
                )
        elif p.levels or p.acceptable_levels or p.score_q:
            raise ValueError(f"{p.id}: only Score parameters may declare levels")
    if require_complete and (
        next(p for p in params if p.id == "faithful").kind != "gate"
    ):
        raise ValueError("faithful must remain a preservation gate")


def threshold_of(p: Param, default: float = DEFAULT_THRESHOLD) -> float:
    # No implicit fallback: a missing floor is a broken contract.
    if p.threshold is None:
        raise ValueError(f"{p.id}: no explicit floor")
    return p.threshold


def required() -> list[Param]:
    return list(BATTERY)


def manifest_hash(params: list[Param] | None = None) -> str:
    payload = {
        "schema_version": SCHEMA_VERSION,
        "parameters": [asdict(p) for p in (BATTERY if params is None else params)],
    }
    raw = json.dumps(
        payload,
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
        allow_nan=False,
    )
    return hashlib.sha256(raw.encode()).hexdigest()


def manifest_metadata(params: list[Param] | None = None) -> dict:
    chosen = BATTERY if params is None else params
    statuses = {p.calibration_status for p in chosen}
    return {
        "schema_version": SCHEMA_VERSION,
        "rubric_version": RUBRIC_VERSION,
        "judge_model": DEFAULT_JUDGE,
        "manifest_hash": manifest_hash(chosen),
        "calibration_status": "validated"
        if statuses == {"validated"}
        else ("insufficient_data" if "insufficient_data" in statuses else "pending"),
        "acceptance": "all_parameters_all_scopes",
    }


def rubric_hash(params: list[Param] | None = None) -> str:
    """Identify evaluator definitions independently of floors and their provenance.

    `fix` is excluded: it is the writer's repair instruction and never reaches the judge, so editing it does not
    invalidate scores or floors measured with the same questions.
    """
    rows = []
    for p in BATTERY if params is None else params:
        row = asdict(p)
        for key in (
            "threshold",
            "calibration_status",
            "floor_origin",
            "calibration_context",
            "fix",
        ):
            row.pop(key)
        rows.append(row)
    raw = json.dumps(
        rows, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False
    )
    return hashlib.sha256(raw.encode()).hexdigest()


def param_hash(p: Param) -> str:
    """One parameter's judge-facing definition: what a floor measured for it applies to.

    Leaves out floors and their provenance, the writer-only `fix` line and the rubric version label, so changing one
    parameter's question invalidates that parameter's floor and no other.
    """
    row = asdict(p)
    for key in (
        "threshold",
        "calibration_status",
        "floor_origin",
        "calibration_context",
        "fix",
        "rubric_version",
    ):
        row.pop(key)
    raw = json.dumps(
        row, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False
    )
    return hashlib.sha256(raw.encode()).hexdigest()


def calibration_matches(p: Param, context: dict) -> tuple[bool, str]:
    """A calibrated floor applies only to the exact evaluator/profile it measured."""
    if p.calibration_status != "validated":
        return False, p.calibration_status
    changed = [
        key
        for key in SCORER_CONTEXT_FIELDS
        if p.calibration_context.get(key) != context.get(key)
    ]
    return (
        (False, "calibration context differs: " + ", ".join(changed))
        if changed
        else (True, "validated")
    )


def use(params: list[Param]) -> None:
    """Swap the complete validated active contract in place."""
    validate(params)
    BATTERY[:] = params
    BY_ID.clear()
    BY_ID.update({p.id: p for p in params})


def load(path: str | Path = BATTERY_FILE) -> list[Param]:
    def duplicate_keys(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"duplicate JSON key: {key}")
            result[key] = value
        return result

    document = json.loads(Path(path).read_text(), object_pairs_hook=duplicate_keys)
    if not isinstance(document, dict) or set(document) != {"meta", "parameters"}:
        raise ValueError("manifest requires exactly meta and parameters")
    meta, rows = document["meta"], document["parameters"]
    if not isinstance(meta, dict) or meta.get("schema_version") != SCHEMA_VERSION:
        raise ValueError(
            "unsupported or missing battery schema version; regenerate the manifest"
        )
    if meta.get("judge_model") != DEFAULT_JUDGE:
        raise ValueError("manifest judge model differs from the pinned scoring model")
    if not isinstance(rows, list):
        raise ValueError("parameters must be an array")
    params = []
    fields = set(Param.__dataclass_fields__)
    for row in rows:
        if not isinstance(row, dict) or set(row) != fields:
            raise ValueError(
                "each parameter must provide every schema field and no unknown fields"
            )
        try:
            params.append(
                Param(
                    **{
                        **row,
                        "levels": tuple(row["levels"]),
                        "acceptable_levels": tuple(row["acceptable_levels"]),
                    }
                )
            )
        except (TypeError, KeyError) as exc:
            raise ValueError("invalid parameter data") from exc
    validate(params)
    if meta.get("manifest_hash") != manifest_hash(params):
        raise ValueError(
            "manifest hash mismatch; regenerate instead of editing unchecked JSON"
        )
    if meta.get("rubric_version") != RUBRIC_VERSION:
        raise ValueError("manifest rubric version mismatch")
    return params


def dump(path: str | Path, params: list[Param], meta: dict | None = None) -> None:
    validate(params)
    document = {
        "meta": {**(meta or {}), **manifest_metadata(params)},
        "parameters": [asdict(p) for p in params],
    }
    Path(path).write_text(
        json.dumps(document, indent=2, ensure_ascii=False, allow_nan=False) + "\n"
    )


if BATTERY_FILE.exists():
    use(load(BATTERY_FILE))
