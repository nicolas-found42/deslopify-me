"""Fail-closed evaluation records shared by scoring, search and final reporting.

Probabilities, rubric expectations and literal counts are different measurements.
Only a criterion's acceptance probability is compared with its declared floor.
Raw evidence remains attached to the exact text and policy that were evaluated.
"""

from __future__ import annotations

import hashlib
import json
import math
from dataclasses import asdict, dataclass, field
from typing import Any, Mapping

SCHEMA_VERSION = "deslop-evaluation-v2"
# Published Jev responses round Score probabilities and expectation to two decimals.
# E.g. https://docs.typesafe.ai/cookbooks/entity_alignment stores score=.19 with
# probabilities {.81, .18, .01}, whose reconstructed expectation is .20.
SCORE_ROUNDING_UNIT = 0.005


class EvaluationError(ValueError):
    """Missing, malformed or unbound evaluator evidence; never an approval."""


class ContextBudgetExceeded(EvaluationError):
    """The complete evidence cannot fit the configured evaluator context budget."""


def text_hash(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def policy_hash(value: Any) -> str:
    return text_hash(
        json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    )


def probability(value: Any, label: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise EvaluationError(
            f"{label}: expected a numeric probability, not {type(value).__name__}"
        )
    if not math.isfinite(value) or not 0 <= value <= 1:
        raise EvaluationError(f"{label}: probability must be finite and in [0, 1]")
    return float(value)


def validate_scores(
    scores: Mapping[str, Any], expected: Mapping[str, Any] | set[str]
) -> dict[str, float]:
    if not isinstance(scores, Mapping):
        raise EvaluationError("Scores must be a mapping keyed by every parameter ID")
    ids = set(expected)
    if not ids:
        raise EvaluationError("An empty scoring manifest cannot certify text")
    missing, extra = ids - set(scores), set(scores) - ids
    if missing or extra:
        raise EvaluationError(
            f"Score IDs differ from the manifest; missing={sorted(missing)}, unexpected={sorted(extra)}"
        )
    return {pid: probability(scores[pid], pid) for pid in sorted(ids)}


@dataclass(frozen=True)
class ScoreRecord:
    parameter: str
    score: float
    kind: str
    candidate_hash: str
    original_hash: str
    context_hash: str
    stage: str
    model: str = ""
    request_id: str = ""
    rubric_version: str = ""
    calibration_status: str = "provisional"
    expected_level: float | None = None
    probabilities: dict[str, float] = field(default_factory=dict)
    legend: dict[str, Any] = field(default_factory=dict)
    confidence: float | None = None
    evidence: list[dict] = field(default_factory=list)
    raw: dict = field(default_factory=dict)
    normalization: dict = field(default_factory=dict)

    def to_dict(self) -> dict:
        return asdict(self)


def answer_record(
    pid: str,
    raw: Any,
    *,
    kind: str,
    levels: tuple = (),
    acceptable_levels: tuple = (),
    candidate: str = "",
    original: str = "",
    context: Any = None,
    stage: str = "search",
    model: str = "",
    request_id: str = "",
    rubric_version: str = "",
    calibration_status: str = "provisional",
    evidence: list[dict] | None = None,
    invert: bool = False,
) -> ScoreRecord:
    """Validate raw wire fields before SDK coercion and keep the full distribution.

    `invert` is for a Noul that asks whether a defect is present: the parameter's
    score is then 1 - P(defect), and the raw probability stays in `raw`.
    """
    if not isinstance(raw, dict):
        raise EvaluationError(f"{pid}: missing typed answer")
    expected_type = "score" if kind == "score" else "noul"
    if raw.get("type") != expected_type:
        raise EvaluationError(
            f"{pid}: expected {expected_type} answer, received {raw.get('type')!r}"
        )
    probs, legend, expectation, confidence, normalization = {}, {}, None, None, {}
    if expected_type == "noul":
        value = probability(raw.get("noul"), pid)
        if invert:
            normalization = {
                "polarity": "defect_present",
                "defect_probability": value,
                "score": "1 - defect_probability",
            }
            value = 1.0 - value
    else:
        if (
            len(levels) < 2
            or not acceptable_levels
            or any(
                type(i) is not int or i not in range(len(levels))
                for i in acceptable_levels
            )
        ):
            raise EvaluationError(
                f"{pid}: Score rubric requires explicit valid acceptable levels"
            )
        keys = {str(i) for i in range(len(levels))}
        raw_probs, raw_legend = raw.get("probabilities"), raw.get("legend")
        if not isinstance(raw_probs, dict) or not isinstance(raw_legend, dict):
            raise EvaluationError(
                f"{pid}: complete Score probabilities and legend are required"
            )
        # JSON has string keys. Supporting integer keys makes deterministic offline fixtures ergonomic.
        probs = {
            str(k): probability(v, f"{pid}.probabilities.{k}")
            for k, v in raw_probs.items()
        }
        legend = {str(k): v for k, v in raw_legend.items()}
        if len(probs) != len(raw_probs) or set(probs) != keys or set(legend) != keys:
            raise EvaluationError(
                f"{pid}: Score distribution/legend does not cover exactly the declared levels"
            )
        total = sum(probs.values())
        sum_tolerance = len(levels) * SCORE_ROUNDING_UNIT + 1e-9
        if total <= 0 or abs(total - 1.0) > sum_tolerance:
            raise EvaluationError(
                f"{pid}: Score probability sum exceeds the documented serialization-rounding bound"
            )
        if any(legend[str(i)] != levels[i] for i in range(len(levels))):
            raise EvaluationError(
                f"{pid}: returned Score legend differs from the requested rubric"
            )
        expectation = raw.get("score")
        if (
            isinstance(expectation, bool)
            or not isinstance(expectation, (int, float))
            or not math.isfinite(expectation)
            or not 0 <= expectation <= len(levels) - 1
        ):
            raise EvaluationError(f"{pid}: invalid expected rubric level")
        expectation_tolerance = (
            sum(range(len(levels))) + 1
        ) * SCORE_ROUNDING_UNIT + 1e-9
        if (
            abs(expectation - sum(int(k) * v for k, v in probs.items()))
            > expectation_tolerance
        ):
            raise EvaluationError(
                f"{pid}: expected level disagrees with its probability distribution"
            )
        confidence = probability(raw.get("confidence"), f"{pid}.confidence")
        accepted_mass = sum(probs[str(i)] for i in acceptable_levels)
        # A rounding correction may lower acceptance evidence; it must never raise
        # a failing raw acceptable-level mass over its mandatory floor.
        value = min(1.0, accepted_mass, accepted_mass / total)
        normalization = {
            "raw_probability_sum": total,
            "raw_acceptable_mass": accepted_mass,
            "normalized_acceptable_mass": accepted_mass / total,
            "acceptance_method": "min(raw_mass, normalized_mass)",
            "probability_sum_rounding_bound": sum_tolerance,
            "expectation_rounding_bound": expectation_tolerance,
        }
    return ScoreRecord(
        pid,
        probability(value, pid),
        kind,
        text_hash(candidate),
        text_hash(original),
        policy_hash(context),
        stage,
        model,
        request_id,
        rubric_version,
        calibration_status,
        expectation,
        probs,
        legend,
        confidence,
        list(evidence or []),
        dict(raw),
        normalization,
    )


@dataclass(frozen=True)
class EvaluationResult:
    candidate_hash: str
    policy_hash: str
    status: str
    complete: bool
    passed: bool
    parameters: dict[str, dict]
    errors: tuple[str, ...]
    exact_preservation: bool
    semantic_preservation: bool
    repeatability_checked: bool
    final_verifier_checked: bool
    schema_version: str = SCHEMA_VERSION

    def to_dict(self) -> dict:
        return asdict(self)


def evaluate(
    scores: Mapping[str, Any],
    floors: Mapping[str, Any],
    *,
    candidate: str,
    policy: str,
    exact: bool,
    semantic: bool,
    repeated: bool = False,
    final_verified: bool = False,
    bound_hash: str | None = None,
    extra_errors: tuple[str, ...] = (),
) -> EvaluationResult:
    """The only certification predicate: complete evidence AND every floor AND every gate."""
    errors = list(extra_errors)
    parameters = {}
    try:
        checked = validate_scores(scores, floors)
    except EvaluationError as exc:
        checked = {}
        errors.append(str(exc))
    if not floors:
        errors.append("No mandatory criteria configured")
    for pid, floor in floors.items():
        try:
            threshold = probability(floor, f"{pid}.floor")
            if threshold <= 0:
                raise EvaluationError(
                    f"{pid}.floor: a mandatory acceptance floor must be greater than zero"
                )
            value = probability(scores.get(pid), pid)
            passed = value >= threshold
            parameters[pid] = {
                "score": value,
                "floor": threshold,
                "passed": passed,
                "status": "PASS" if passed else "FAIL",
                "margin": value - threshold,
            }
        except EvaluationError as exc:
            errors.append(str(exc))
            parameters[pid] = {
                "score": None,
                "floor": floor
                if isinstance(floor, (int, float)) and math.isfinite(floor)
                else None,
                "passed": False,
                "status": "INCOMPLETE",
                "margin": None,
            }
    if bound_hash is not None and bound_hash != text_hash(candidate):
        errors.append("Evaluation evidence belongs to a different candidate hash")
    complete = bool(checked) and not errors
    passed = (
        complete
        and all(p["passed"] for p in parameters.values())
        and exact
        and semantic
        and repeated
        and final_verified
    )
    status = (
        "PASS"
        if passed
        else "INCOMPLETE"
        if not complete or not repeated or not final_verified
        else "FAIL"
    )
    return EvaluationResult(
        text_hash(candidate),
        policy,
        status,
        complete,
        passed,
        parameters,
        tuple(dict.fromkeys(errors)),
        exact,
        semantic,
        repeated,
        final_verified,
    )


def estimated_tokens(value: Any) -> int:
    """Operational estimate with margin for prose, not an exact provider token count.

    2.5 UTF-8 bytes/token budgets more tokens than a typical English prose
    estimate. The provider enforces its real tokenizer limit; context errors
    fail closed. Evidence is never truncated to make an oversized request fit.
    Budgets are configurable on JevScorer for the selected provider/model.
    """
    size = len(
        json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    )
    return math.ceil(size / 2.5)


def question_batches(
    state: Any,
    questions: Mapping[str, Any],
    *,
    max_request_tokens: int = 60000,
    max_state_question_tokens: int = 30000,
) -> list[dict]:
    """Bound both repeated-state+one-question and complete-request size; never truncate evidence."""
    if not questions:
        return []
    if max_request_tokens < 1 or max_state_question_tokens < 1:
        raise ValueError("Evaluator context budgets must be positive")
    state_size = estimated_tokens({"state": state}) + 256  # envelope reserve
    batches, batch, size = [], {}, state_size
    for key, question in questions.items():
        serialized = (
            question.model_dump() if hasattr(question, "model_dump") else question
        )
        cost = estimated_tokens({key: serialized}) + 32
        if state_size + cost > min(max_request_tokens, max_state_question_tokens):
            raise ContextBudgetExceeded(
                f"Complete state and question {key!r} exceed the configured context budget; no content was truncated"
            )
        if batch and size + cost > max_request_tokens:
            batches.append(batch)
            batch, size = {}, state_size
        batch[key] = question
        size += cost
    if batch:
        batches.append(batch)
    return batches
