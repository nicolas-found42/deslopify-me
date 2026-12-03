#!/usr/bin/env python3
"""Offline, grouped calibration of mandatory decision floors.

Input is JSONL: one metadata record, then independently labeled document records.
No model calls are made. Synthetic diagnostics can never validate a production floor.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from datetime import datetime, timezone
from functools import lru_cache
from pathlib import Path
from statistics import NormalDist

from policy import battery

DATASET_VERSION = 1
REPORT_VERSION = 1
SPLITS = ("development", "calibration", "frozen_test")
SCORER_FIELDS = battery.SCORER_CONTEXT_FIELDS


def canonical_digest(value) -> str:
    raw = json.dumps(
        value,
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
        allow_nan=False,
    )
    return hashlib.sha256(raw.encode()).hexdigest()


def rubric_hash(params=None) -> str:
    """Stable across floor promotion, sensitive to every evaluator definition."""
    return battery.rubric_hash(params)


def frozen_digest(records: list[dict]) -> str:
    """Freeze cases and human labels, independently of subsequently collected scores."""
    keys = (
        "id",
        "family_id",
        "split",
        "genre",
        "word_count",
        "original",
        "text",
        "labels",
        "document_acceptable",
        "label_origin",
        "annotators",
        "adjudicated",
    )
    return canonical_digest(
        [
            {key: row[key] for key in keys}
            for row in sorted(records, key=lambda r: r["id"])
            if row["split"] == "frozen_test"
        ]
    )


def _nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def _probability(value, *, positive=False):
    return (
        not isinstance(value, bool)
        and isinstance(value, (int, float))
        and math.isfinite(value)
        and (0 < value if positive else 0 <= value)
        and value <= 1
    )


PROMPT_VERSION = "3.0"  # rubric 3.0 asks affirmative defect questions; scores from 2.0 prompts are not comparable


def _scoring_context(scorer, params=None, *, production=False):
    from policy.preservation import AUTO_ACCEPT

    if (
        not isinstance(scorer, dict)
        or set(scorer) != set(SCORER_FIELDS)
        or any(not _nonempty(scorer.get(k)) for k in SCORER_FIELDS)
    ):
        raise ValueError(f"scorer metadata requires exactly {', '.join(SCORER_FIELDS)}")
    if scorer["model"] != battery.DEFAULT_JUDGE or scorer["rubric_hash"] != rubric_hash(
        params
    ):
        raise ValueError(
            "dataset scorer model or rubric differs from the pinned production contract"
        )
    if (
        scorer["prompt_version"] != PROMPT_VERSION
        or any(
            scorer[key] != "2.0"
            for key in (
                "normalizer_version",
                "segmenter_version",
                "semantic_audit_version",
            )
        )
        or scorer["semantic_floor"] != str(AUTO_ACCEPT)
    ):
        raise ValueError(
            "dataset scoring pipeline versions or semantic floor differ from production"
        )
    if not scorer["unit_words"].isdigit() or int(scorer["unit_words"]) < 1:
        raise ValueError("scorer unit_words must be a positive integer string")
    if production and any(
        scorer[key] != "typesafe_sdk"
        for key in ("evaluator_adapter", "evidence_origin")
    ):
        raise ValueError(
            "production score provenance requires the TypeSafe SDK; injected scores are diagnostic only"
        )


def _served_models(value):
    if (
        not isinstance(value, list)
        or not value
        or any(not _nonempty(v) for v in value)
        or any(
            v.removeprefix("typesafe/")
            != battery.DEFAULT_JUDGE.removeprefix("typesafe/")
            for v in value
        )
    ):
        raise ValueError(
            "observed served_models must identify the pinned production judge"
        )
    return {v.removeprefix("typesafe/") for v in value}


def _score_provenance(value):
    if not isinstance(value, dict):
        raise ValueError("human calibration requires observed typed score provenance")
    _served_models(value.get("served_models"))
    digest = value.get("raw_evidence_digest", "")
    if (
        type(value.get("typed_response_count")) is not int
        or value["typed_response_count"] < 1
        or not isinstance(digest, str)
        or len(digest) != 64
        or any(c not in "0123456789abcdef" for c in digest)
    ):
        raise ValueError(
            "human calibration requires typed responses and their raw evidence digest"
        )


def load_dataset(path, params=None, *, diagnostic=False):
    params = battery.BATTERY if params is None else params
    raw = Path(path).read_text()
    items = []
    for number, line in enumerate(raw.splitlines(), 1):
        if not line.strip():
            continue
        try:
            items.append(json.loads(line))
        except json.JSONDecodeError as exc:
            raise ValueError(f"invalid JSON on line {number}") from exc
    if (
        not items
        or not isinstance(items[0], dict)
        or items[0].get("type") != "metadata"
    ):
        raise ValueError("first JSONL record must be metadata")
    meta, records = items[0], items[1:]
    validate_dataset(meta, records, params, diagnostic=diagnostic)
    return meta, records, hashlib.sha256(raw.encode()).hexdigest()


def validate_dataset(meta, records, params=None, *, diagnostic=False):
    """Validate the same provenance and split contract for CLI and Python callers."""
    params = battery.BATTERY if params is None else params
    ids = {p.id for p in params}
    if not isinstance(meta, dict) or meta.get("type") != "metadata":
        raise ValueError("dataset metadata record is required")
    if meta.get("schema_version") != DATASET_VERSION or not _nonempty(meta.get("name")):
        raise ValueError("invalid dataset schema version or name")
    if meta.get("label_source") not in ("human", "synthetic_diagnostic"):
        raise ValueError("label_source must be human or synthetic_diagnostic")
    if meta["label_source"] == "synthetic_diagnostic" and not diagnostic:
        raise ValueError(
            "synthetic diagnostics require --diagnostic and can never validate floors"
        )
    _scoring_context(
        meta.get("scorer"), params, production=meta["label_source"] == "human"
    )
    if not _nonempty(meta.get("frozen_at")) or not _nonempty(
        meta.get("annotation_protocol")
    ):
        raise ValueError("frozen_at and annotation_protocol are required")
    if not records:
        raise ValueError("dataset has no records")
    seen, families, text_families = set(), {}, {}
    present_splits = set()
    for row in records:
        if not isinstance(row, dict):
            raise ValueError("every document record must be an object")
        for key in ("id", "family_id", "genre", "original", "text"):
            if not _nonempty(row.get(key)):
                raise ValueError(f"record requires nonempty {key}")
        rid = row["id"]
        if rid in seen:
            raise ValueError(f"duplicate record ID: {rid}")
        seen.add(rid)
        split = row.get("split")
        if split not in SPLITS:
            raise ValueError(f"{rid}: invalid split")
        present_splits.add(split)
        family = row["family_id"]
        if family in families and families[family] != split:
            raise ValueError(f"document-family leakage: {family}")
        families[family] = split
        # One map covers both roles: a rewrite used as another case's source is
        # still the same document family, even when its case ID and role change.
        for text in (row["original"], row["text"]):
            digest = canonical_digest(" ".join(text.split()))
            if digest in text_families and text_families[digest] != family:
                raise ValueError(
                    f"{rid}: repeated source/text appears in different document families"
                )
            text_families[digest] = family
        if type(row.get("word_count")) is not int or row["word_count"] < 1:
            raise ValueError(f"{rid}: positive word_count required")
        if row["word_count"] != len(row["text"].split()):
            raise ValueError(
                f"{rid}: word_count must count whitespace-separated text words"
            )
        if not isinstance(row.get("labels"), dict) or set(row["labels"]) != ids:
            raise ValueError(
                f"{rid}: every mandatory parameter needs a human/diagnostic label"
            )
        if any(type(value) is not bool for value in row["labels"].values()):
            raise ValueError(f"{rid}: labels must be booleans, not judge probabilities")
        if not isinstance(row.get("scores"), dict) or set(row["scores"]) != ids:
            raise ValueError(f"{rid}: scores must contain every mandatory ID")
        if any(v is not None and not _probability(v) for v in row["scores"].values()):
            raise ValueError(
                f"{rid}: invalid score (use null for unavailable evidence)"
            )
        if (
            type(row.get("hard_gates_pass")) is not bool
            or type(row.get("document_acceptable")) is not bool
        ):
            raise ValueError(
                f"{rid}: hard_gates_pass and document_acceptable must be booleans"
            )
        if row["document_acceptable"] and not all(row["labels"].values()):
            raise ValueError(
                f"{rid}: a document with a failing requirement cannot be labeled acceptable"
            )
        if row.get("label_origin") != meta["label_source"]:
            raise ValueError(f"{rid}: mixed or mislabeled provenance")
        if (
            not isinstance(row.get("annotators"), list)
            or any(not _nonempty(a) for a in row["annotators"])
            or type(row.get("adjudicated")) is not bool
        ):
            raise ValueError(f"{rid}: annotation provenance required")
        if meta["label_source"] == "human" and (
            len(set(row["annotators"])) < 2 or row["adjudicated"] is not True
        ):
            raise ValueError(
                f"{rid}: human calibration requires independent annotators and adjudication"
            )
        if meta["label_source"] == "human":
            _score_provenance(row.get("score_provenance"))
    if present_splits != set(SPLITS):
        raise ValueError(
            "development, calibration and frozen_test splits must all be present"
        )
    if meta.get("frozen_test_digest") != frozen_digest(records):
        raise ValueError("frozen test cases or labels changed since freezing")


@lru_cache(maxsize=32768)
def binomial_upper(errors: int, count: int, confidence: float = 0.95) -> float:
    """Exact one-sided Clopper-Pearson upper limit, with no optional dependency."""
    if not 0 <= errors <= count or not 0 < confidence < 1:
        raise ValueError("invalid binomial counts/confidence")
    if count == 0 or errors == count:
        return 1.0
    alpha = 1 - confidence
    if errors == 0:
        return -math.expm1(math.log(alpha) / count)

    def cdf(p):
        logs = [
            math.lgamma(count + 1)
            - math.lgamma(k + 1)
            - math.lgamma(count - k + 1)
            + k * math.log(p)
            + (count - k) * math.log1p(-p)
            for k in range(errors + 1)
        ]
        largest = max(logs)
        return math.exp(largest) * sum(math.exp(x - largest) for x in logs)

    low, high = errors / count, 1.0
    for _ in range(70):
        middle = (low + high) / 2
        if middle >= 1:
            break
        if cdf(middle) > alpha:
            low = middle
        else:
            high = middle
    return (low + high) / 2


def wilson_interval(successes, count, confidence=0.95):
    if count == 0:
        return [0.0, 1.0]
    z = NormalDist().inv_cdf((1 + confidence) / 2)
    p = successes / count
    denominator = 1 + z * z / count
    center = (p + z * z / (2 * count)) / denominator
    radius = z * math.sqrt((p * (1 - p) + z * z / (4 * count)) / count) / denominator
    return [max(0.0, center - radius), min(1.0, center + radius)]


def _error_stats(errors, count, confidence):
    return {
        "errors": errors,
        "count": count,
        "rate": errors / count if count else None,
        "interval": wilson_interval(errors, count, confidence),
        "upper_bound": binomial_upper(errors, count, confidence),
    }


def classification_metrics(records, label, predict, *, confidence=0.95):
    bad, good, fa, fr = 0, 0, 0, 0
    bad_families, good_families = {}, {}
    for row in records:
        truth, accepted = label(row), predict(row)
        family = row["family_id"]
        if truth:
            good += 1
            fr += int(not accepted)
            good_families[family] = good_families.get(family, False) or not accepted
        else:
            bad += 1
            fa += int(accepted)
            bad_families[family] = bad_families.get(family, False) or accepted
    return {
        "records": len(records),
        "families": len({r["family_id"] for r in records}),
        "record_false_accept": _error_stats(fa, bad, confidence),
        "record_false_reject": _error_stats(fr, good, confidence),
        "family_false_accept": _error_stats(
            sum(bad_families.values()), len(bad_families), confidence
        ),
        "family_false_reject": _error_stats(
            sum(good_families.values()), len(good_families), confidence
        ),
    }


def score_passes(row, pid, floor):
    score = row["scores"][pid]
    return score is not None and score >= floor


def _rule_metrics(records, pid, floor, confidence):
    return classification_metrics(
        records,
        lambda row: row["labels"][pid],
        lambda row: score_passes(row, pid, floor),
        confidence=confidence,
    )


def reliability(records, pid, bins=10):
    observed = [
        (r["scores"][pid], r["labels"][pid])
        for r in records
        if r["scores"][pid] is not None
    ]
    points = []
    for index in range(bins):
        chunk = [(p, y) for p, y in observed if min(int(p * bins), bins - 1) == index]
        if chunk:
            points.append(
                {
                    "lower": index / bins,
                    "upper": (index + 1) / bins,
                    "count": len(chunk),
                    "mean_probability": sum(p for p, _ in chunk) / len(chunk),
                    "observed_acceptability": sum(y for _, y in chunk) / len(chunk),
                }
            )
    return {
        "brier_score": sum((p - int(y)) ** 2 for p, y in observed) / len(observed)
        if observed
        else None,
        "missing_scores": len(records) - len(observed),
        "bins": points,
        "note": "Descriptive reliability, not evidence of independence or perfect calibration.",
    }


def _within_risk(metrics, policy):
    return (
        metrics["family_false_accept"]["upper_bound"] <= policy["max_false_accept"]
        and metrics["family_false_reject"]["upper_bound"] <= policy["max_false_reject"]
    )


def choose_floor(records, param, policy):
    """Use only calibration families. Frozen test observations never reach here."""
    if any(r["split"] != "calibration" for r in records):
        raise ValueError("floor selection may only use the calibration split")
    values = {
        float(r["scores"][param.id])
        for r in records
        if r["scores"][param.id] is not None
    }
    candidates = {float(param.threshold), 1.0}
    for value in values:
        if value > 0:
            candidates.add(value)
        higher = math.nextafter(value, math.inf)
        if 0 < higher <= 1:
            candidates.add(higher)
    results = []
    for floor in sorted(candidates):
        # Most boundaries are plainly outside policy. Avoid exact CDF work for
        # them; repeated counts also share the bounded binomial cache above.
        good, bad = {}, {}
        for row in records:
            group = good if row["labels"][param.id] else bad
            error = (
                not score_passes(row, param.id, floor)
                if group is good
                else score_passes(row, param.id, floor)
            )
            group[row["family_id"]] = group.get(row["family_id"], False) or error
        if (
            not good
            or not bad
            or sum(bad.values()) / len(bad) > policy["max_false_accept"]
            or sum(good.values()) / len(good) > policy["max_false_reject"]
        ):
            continue
        metrics = _rule_metrics(records, param.id, floor, policy["confidence"])
        if _within_risk(metrics, policy):
            results.append((floor, metrics))
    if not results:
        return {
            "status": "insufficient_data_or_no_feasible_floor",
            "floor": None,
            "provisional_floor": param.threshold,
            "candidates": len(candidates),
            "at_provisional_floor": _rule_metrics(
                records, param.id, param.threshold, policy["confidence"]
            ),
        }
    floor, metrics = min(
        results,
        key=lambda item: (
            item[1]["family_false_reject"]["rate"],
            item[1]["family_false_accept"]["rate"],
            abs(item[0] - param.threshold),
            item[0],
        ),
    )
    return {
        "status": "candidate",
        "floor": floor,
        "candidates": len(candidates),
        "metrics": metrics,
        "note": "Adaptively selected; approval requires independent frozen-test validation.",
    }


def evaluate(records, thresholds, confidence):
    per_rule = {
        pid: {
            **_rule_metrics(records, pid, floor, confidence),
            "reliability": reliability(records, pid),
        }
        for pid, floor in thresholds.items()
    }
    conjunction = classification_metrics(
        records,
        lambda row: row["document_acceptable"],
        lambda row: (
            row["hard_gates_pass"]
            and all(score_passes(row, pid, floor) for pid, floor in thresholds.items())
        ),
        confidence=confidence,
    )
    strata = {}
    selectors = {
        "genre": lambda row: row["genre"],
        "length": lambda row: (
            "1-100"
            if row["word_count"] <= 100
            else ("101-500" if row["word_count"] <= 500 else "501+")
        ),
    }
    for dimension, selector in selectors.items():
        strata[dimension] = {}
        for name in sorted({selector(r) for r in records}):
            subset = [r for r in records if selector(r) == name]
            strata[dimension][name] = classification_metrics(
                subset,
                lambda row: row["document_acceptable"],
                lambda row: (
                    row["hard_gates_pass"]
                    and all(
                        score_passes(row, pid, floor)
                        for pid, floor in thresholds.items()
                    )
                ),
                confidence=confidence,
            )
    return {
        "per_parameter": per_rule,
        "mandatory_conjunction": conjunction,
        "strata": strata,
    }


def run_calibration(meta, records, dataset_digest, params, policy):
    validate_dataset(
        meta,
        records,
        params,
        diagnostic=meta.get("label_source") == "synthetic_diagnostic",
    )
    if any(
        not _probability(policy.get(key), positive=True) or policy[key] >= 1
        for key in ("max_false_accept", "max_false_reject", "confidence")
    ):
        raise ValueError(
            "risk targets and confidence must be finite and strictly between 0 and 1"
        )
    by_split = {split: [r for r in records if r["split"] == split] for split in SPLITS}
    choices = {p.id: choose_floor(by_split["calibration"], p, policy) for p in params}
    thresholds = {
        p.id: choices[p.id]["floor"]
        if choices[p.id]["floor"] is not None
        else p.threshold
        for p in params
    }
    # Bonferroni covers two error bounds for every rule and the complete conjunction.
    comparisons = 2 * (len(params) + 1)
    frozen_confidence = 1 - (1 - policy["confidence"]) / comparisons
    evaluations = {
        split: evaluate(
            rows,
            thresholds,
            frozen_confidence if split == "frozen_test" else policy["confidence"],
        )
        for split, rows in by_split.items()
    }
    frozen = evaluations["frozen_test"]
    sufficient = (
        all(c["floor"] is not None for c in choices.values())
        and all(_within_risk(m, policy) for m in frozen["per_parameter"].values())
        and _within_risk(frozen["mandatory_conjunction"], policy)
    )
    status = (
        "diagnostic_only"
        if meta["label_source"] != "human"
        else "validated"
        if sufficient
        else "insufficient_data"
    )
    report = {
        "schema_version": REPORT_VERSION,
        "status": status,
        "label_source": meta["label_source"],
        "dataset_name": meta["name"],
        "dataset_digest": dataset_digest,
        "frozen_test_digest": meta["frozen_test_digest"],
        "base_manifest_hash": battery.manifest_hash(params),
        "rubric_hash": rubric_hash(params),
        "scorer": meta["scorer"],
        "policy": policy,
        "thresholds": thresholds,
        "selection": choices,
        "evaluations": evaluations,
        "confidence_policy": {
            "risk_unit": "independent document family; any error within a class counts",
            "selection": "adaptive calibration search; bounds are descriptive until frozen evaluation",
            "frozen_per_bound_confidence": frozen_confidence,
            "frozen_familywise_confidence": policy["confidence"],
            "comparisons": comparisons,
        },
        "limitations": [
            "Synthetic labels and synthetic scores are diagnostics only.",
            "A passed statistical check does not prove zero risk or semantic correctness.",
            "The frozen test must not be reused to tune prompts, rules or thresholds after inspecting results.",
            "Stratum metrics are descriptive; sparse genres and lengths require more independent examples.",
        ],
    }
    report["report_digest"] = canonical_digest(report)
    return report


def validate_report_for_promotion(report, params):
    """Promotion checks evidence identity, complete coverage and actual holdout bounds."""
    if not isinstance(report, dict) or report.get("schema_version") != REPORT_VERSION:
        raise ValueError("unsupported calibration report")
    body = {k: v for k, v in report.items() if k != "report_digest"}
    if report.get("report_digest") != canonical_digest(body):
        raise ValueError("calibration report digest mismatch")
    if report.get("status") != "validated" or report.get("label_source") != "human":
        raise ValueError(
            "only independently human-labeled validated reports may promote floors"
        )
    if report.get("base_manifest_hash") != battery.manifest_hash(params) or report.get(
        "rubric_hash"
    ) != rubric_hash(params):
        raise ValueError("report was produced for a different battery")
    _scoring_context(report.get("scorer"), params, production=True)
    thresholds = report.get("thresholds", {})
    if set(thresholds) != {p.id for p in params} or any(
        not _probability(v, positive=True) for v in thresholds.values()
    ):
        raise ValueError("every mandatory parameter needs a valid calibrated floor")
    frozen = report.get("evaluations", {}).get("frozen_test", {})
    metrics = frozen.get("per_parameter", {})
    if set(metrics) != set(thresholds) or not all(
        _within_risk(m, report["policy"]) for m in metrics.values()
    ):
        raise ValueError("frozen-test parameter risk bounds do not satisfy policy")
    if not _within_risk(frozen.get("mandatory_conjunction", {}), report["policy"]):
        raise ValueError("complete mandatory-conjunction risk does not satisfy policy")


def _saved_score_provenance(root, metadata, context):
    """Verify recorded serving identity and the actual typed SDK wire evidence."""
    from policy.evaluation import EvaluationError, answer_record

    if any(
        metadata.get(key) != "typesafe_sdk"
        for key in ("evaluator_adapter", "evidence_origin")
    ):
        raise ValueError(
            "production score provenance rejects injected or unrecorded evaluators"
        )
    expected_models = _served_models(metadata.get("served_models"))
    pairs, observed_models, observed_parameters = [], set(), set()
    for request_path in sorted((root / "requests").glob("*-request.json")):
        response_path = request_path.with_name(
            request_path.name.replace("-request.json", "-response.json")
        )
        if not response_path.exists():
            raise ValueError("saved typed request has no response evidence")
        request, response = (
            json.loads(request_path.read_text()),
            json.loads(response_path.read_text()),
        )
        if request.get("model") != context["model"]:
            raise ValueError("saved request model differs from the scoring context")
        observed_models |= _served_models([response.get("model")])
        questions, answers = request.get("questions"), response.get("answers")
        if (
            not isinstance(questions, dict)
            or not questions
            or not isinstance(answers, dict)
            or set(questions) != set(answers)
        ):
            raise ValueError(
                "saved typed answer IDs differ from the requested questions"
            )
        for key, question in questions.items():
            if not isinstance(question, dict) or question.get("type") not in (
                "noul",
                "score",
            ):
                raise ValueError("saved evaluation question has an unsupported type")
            kind = question["type"]
            levels = tuple(question.get("criteria", ())) if kind == "score" else ()
            try:
                answer_record(
                    key,
                    answers[key],
                    kind=kind,
                    levels=levels,
                    acceptable_levels=(len(levels) - 1,) if levels else (),
                )
            except EvaluationError as exc:
                raise ValueError(f"invalid saved typed response: {exc}") from exc
            if key in battery.EXPECTED_IDS:
                observed_parameters.add(key)
        pairs.append({"request": request, "response": response})
    expected_parameters = {
        p.id for p in battery.BATTERY if p.kind != "gate"
    } - battery.CODE_DECIDABLE  # may be decided without a question
    if (
        not pairs
        or observed_models != expected_models
        or not expected_parameters <= observed_parameters
    ):
        raise ValueError(
            "complete typed production score evidence and matching served models are required"
        )
    return {
        "served_models": sorted(metadata["served_models"]),
        "typed_response_count": len(pairs),
        "raw_evidence_digest": canonical_digest(pairs),
    }


def prepare_annotations(case_manifest, name):
    """Import real saved evidence, leaving every human annotation unanswered.

    Case manifest rows identify id, family_id, split, genre and run_dir. Scores
    cannot be borrowed from a different candidate, source or scoring context.
    """
    from policy.evaluation import text_hash

    cases = [
        json.loads(line)
        for line in Path(case_manifest).read_text().splitlines()
        if line.strip()
    ]
    if not cases:
        raise ValueError("case manifest is empty")
    records, context, ids, families = [], None, set(), {}
    for case in cases:
        if any(
            not _nonempty(case.get(k))
            for k in ("id", "family_id", "split", "genre", "run_dir")
        ):
            raise ValueError("case requires id, family_id, split, genre and run_dir")
        if case["id"] in ids or case["split"] not in SPLITS:
            raise ValueError("duplicate case ID or invalid split")
        ids.add(case["id"])
        if (
            case["family_id"] in families
            and families[case["family_id"]] != case["split"]
        ):
            raise ValueError("document-family leakage in case manifest")
        families[case["family_id"]] = case["split"]
        root = Path(case["run_dir"])
        if not root.is_absolute():
            root = Path(case_manifest).resolve().parent / root
        original, text = (
            (root / "input.txt").read_text(),
            (root / "best.txt").read_text(),
        )
        evidence = json.loads((root / "evaluation.json").read_text())
        metadata, returned = (
            evidence.get("metadata", {}),
            evidence.get("returned_text", {}),
        )
        if metadata.get("source_hash") != text_hash(original) or returned.get(
            "candidate_hash"
        ) != text_hash(text):
            raise ValueError(
                f"{case['id']}: saved evidence is not bound to the input and returned text"
            )
        scored_context = metadata.get("scoring_context", {})
        _scoring_context(scored_context, production=True)
        provenance = _saved_score_provenance(root, metadata, scored_context)
        if context is None:
            context = scored_context
        elif context != scored_context:
            raise ValueError(
                "one calibration dataset cannot mix scoring configurations"
            )
        scores = {}
        for pid in sorted(battery.EXPECTED_IDS):
            value = returned.get("parameters", {}).get(pid, {}).get("score")
            if value is not None and not _probability(value):
                raise ValueError(f"{case['id']}: malformed recorded probability")
            scores[pid] = value
        records.append(
            {
                "id": case["id"],
                "family_id": case["family_id"],
                "split": case["split"],
                "genre": case["genre"],
                "word_count": len(text.split()),
                "original": original,
                "text": text,
                "labels": {pid: None for pid in sorted(battery.EXPECTED_IDS)},
                "scores": scores,
                "hard_gates_pass": all(
                    returned.get(k) is True
                    for k in (
                        "exact_preservation",
                        "semantic_preservation",
                        "repeatability_checked",
                        "final_verifier_checked",
                    )
                ),
                "document_acceptable": None,
                "label_origin": "human",
                "annotators": [],
                "adjudicated": False,
                "evidence_directory": str(root.resolve()),
                "score_provenance": provenance,
                "annotation_notes": {},
            }
        )
    return {
        "type": "metadata",
        "schema_version": DATASET_VERSION,
        "name": name,
        "label_source": "human",
        "annotation_status": "pending_human_labels",
        "annotation_protocol": "",
        "frozen_at": None,
        "frozen_test_digest": None,
        "scorer": context,
    }, records


def write_jsonl(path, metadata, records):
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_text(
        "\n".join(
            json.dumps(row, ensure_ascii=False, allow_nan=False)
            for row in [metadata, *records]
        )
        + "\n"
    )


def freeze_annotations(source, destination):
    """Freeze completed labels once; refuse to conceal edits to a frozen test."""
    import tempfile

    items = [
        json.loads(line)
        for line in Path(source).read_text().splitlines()
        if line.strip()
    ]
    if not items:
        raise ValueError("annotation file is empty")
    meta, records = items[0], items[1:]
    if meta.get("label_source") != "human":
        raise ValueError(
            "only independently human-labeled annotations can be frozen for calibration"
        )
    digest = frozen_digest(records)
    if meta.get("frozen_test_digest") and meta["frozen_test_digest"] != digest:
        raise ValueError(
            "frozen test changed; do not relabel or replace the inspected test to make calibration pass"
        )
    meta["frozen_test_digest"] = digest
    meta["frozen_at"] = meta.get("frozen_at") or datetime.now(timezone.utc).isoformat()
    meta["annotation_status"] = "adjudicated_and_frozen"
    # Validate before touching the requested destination, including in-place use.
    with tempfile.TemporaryDirectory() as tmp:
        check = Path(tmp) / "dataset.jsonl"
        write_jsonl(check, meta, records)
        load_dataset(check)
    write_jsonl(destination, meta, records)
    return len(records), digest


def _preparation_cli(argv):
    parser = argparse.ArgumentParser(
        description="Prepare real run evidence for independent human labels, or freeze completed annotations."
    )
    sub = parser.add_subparsers(dest="command", required=True)
    prepare = sub.add_parser("prepare")
    prepare.add_argument("cases", type=Path)
    prepare.add_argument("--name", required=True)
    prepare.add_argument("--out", required=True, type=Path)
    freeze = sub.add_parser("freeze")
    freeze.add_argument("annotations", type=Path)
    freeze.add_argument("--out", required=True, type=Path)
    args = parser.parse_args(argv)
    if args.command == "prepare":
        meta, records = prepare_annotations(args.cases, args.name)
        write_jsonl(args.out, meta, records)
        print(f"Pending independent human labels: {len(records)} records; {args.out}")
    else:
        count, digest = freeze_annotations(args.annotations, args.out)
        print(f"Frozen {count} annotated records; test digest={digest}; {args.out}")
    return 0


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if argv and argv[0] in ("prepare", "freeze"):
        return _preparation_cli(argv)
    if argv and argv[0] in ("plan", "template", "compare-framing"):
        from calibration_tools.plan import cli

        return cli(argv)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--max-false-accept", required=True, type=float)
    parser.add_argument("--max-false-reject", required=True, type=float)
    parser.add_argument("--confidence", type=float, default=0.95)
    parser.add_argument(
        "--diagnostic",
        action="store_true",
        help="allow explicitly synthetic fixtures without validating floors",
    )
    args = parser.parse_args(argv)
    meta, records, digest = load_dataset(args.dataset, diagnostic=args.diagnostic)
    policy = {
        "max_false_accept": args.max_false_accept,
        "max_false_reject": args.max_false_reject,
        "confidence": args.confidence,
    }
    report = run_calibration(meta, records, digest, battery.BATTERY, policy)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(
        json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n"
    )
    print(
        f"{report['status']}: {len(records)} records, {len({r['family_id'] for r in records})} families; wrote {args.out}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
