"""Aggregate adjudicated evidence and usage for enrolled and matched study outputs."""

import itertools
import random
import statistics
from collections import Counter, defaultdict

ARMS = ("writer_only", "frozen_editor", "proposed_editor")
VERDICT_FIELDS = (
    "repairs",
    "wrong_rules",
    "factual_changes",
    "damaged_spans",
    "collateral_damage",
)
METRICS = (
    "target_repairs",
    "wrong_rule_findings",
    "edits_with_factual_changes",
    "factual_changes",
    "protected_spans_damaged",
    "exact_clean_noops",
    "safe_dirty_improvements",
)


def tally_reviewer(case, evidence, candidate):
    dirty = case["dirty"]
    changed = candidate != case["source"]
    factual = len(evidence["factual_changes"])
    harm = any(evidence[field] for field in VERDICT_FIELDS if field != "repairs")
    return {
        "target_repairs": (len(evidence["repairs"]), len(case["targets"])),
        "wrong_rule_findings": (len(evidence["wrong_rules"]), 1),
        "edits_with_factual_changes": (int(bool(factual)), int(changed)),
        "factual_changes": (factual, int(changed)),
        "protected_spans_damaged": (
            len(evidence["damaged_spans"]),
            len(case["protected"]),
        ),
        "exact_clean_noops": (int(not changed and not dirty), int(not dirty)),
        "safe_dirty_improvements": (
            int(dirty and bool(evidence["repairs"]) and not harm),
            int(dirty),
        ),
    }


def tally(enrolled, cases, runs, ballots):
    results = {}
    for key in enrolled:
        case = cases[key[0]]
        row = runs.get(key)
        metrics = {}
        if not case["dirty"] and row and row["status"] == "valid":
            metrics["exact_clean_noops"] = (int(row["output"] == case["source"]), 1)
        evidence = [ballot[key] for ballot in ballots if key in ballot]
        if row and evidence and len(evidence) == len(ballots):
            scores = [tally_reviewer(case, item, row["output"]) for item in evidence]
            # Require agreement on a successful repair. Count any reported harm for
            # safe improvement, and take the largest reviewer count for harm metrics.
            common_repairs = set.intersection(*(item["repairs"] for item in evidence))
            metrics.update(
                {name: max(score[name] for score in scores) for name in METRICS}
            )
            metrics["target_repairs"] = (len(common_repairs), len(case["targets"]))
            metrics["safe_dirty_improvements"] = (
                int(
                    bool(common_repairs)
                    and all(score["safe_dirty_improvements"][0] for score in scores)
                ),
                int(case["dirty"]),
            )
        results[key] = metrics
    return results


def score_totals(scores, keys):
    totals = {}
    for metric in METRICS:
        values = [scores[key][metric] for key in keys if metric in scores[key]]
        numerator = sum(value[0] for value in values)
        denominator = sum(value[1] for value in values)
        totals[metric] = {
            "count": numerator,
            "denominator": denominator,
            "rate": numerator / denominator if denominator else None,
            "assessed_outputs": len(values),
        }
    return totals


def operational(runs, keys, cases):
    rows = [runs[key] for key in keys if key in runs]
    statuses = Counter(row["status"] for row in rows)
    observed = [receipt for row in rows for receipt in row.get("observed_receipts", [])]
    observed_costs = defaultdict(float)
    for receipt in observed:
        observed_costs[receipt.get("cost_kind", "provider_reported")] += receipt[
            "cost_usd"
        ]
    details = {}
    for field in (
        "writer_calls",
        "judge_calls",
        "questions",
        "paid_calls",
        "cost_usd",
        "seconds",
    ):
        known = [row[field] for row in rows if row[field] is not None]
        details[field] = {
            "known_total": sum(known) if known else None,
            "missing_rows": len(rows) - len(known),
        }
        if field == "seconds":
            details[field]["median"] = statistics.median(known) if known else None
    return {
        "enrolled": len(keys),
        "attempted": len(rows),
        "missing": len(keys) - len(rows),
        "valid": statuses["valid"],
        "verified_generation_runs": sum(
            bool(row.get("verified_window")) and not row.get("evidence_error")
            for row in rows
        ),
        "generation_evidence_errors": [
            {
                "case_id": row["case_id"],
                "replicate": row["replicate"],
                "reason": row["evidence_error"],
            }
            for row in rows
            if row.get("evidence_error")
        ],
        "operational_failures": statuses["failed"] + statuses["fallback"],
        "fallbacks": statuses["fallback"],
        "clean_fallbacks": sum(
            row["status"] == "fallback" and not cases[row["case_id"]]["dirty"]
            for row in rows
        ),
        "missing_writer_prompt_capture": sum(
            row["writer_calls"] != 0 and not row.get("writer_prompt_evidence")
            for row in rows
        ),
        "observed_receipt_count": len(observed),
        "observed_receipt_cost_usd": sum(observed_costs.values()) if observed else None,
        "observed_cost_by_basis_usd": dict(observed_costs),
        "observed_writer_routes": [
            {"model": model, "provider": provider, "calls": count}
            for (model, provider), count in Counter(
                (record["model"], record["provider"])
                for row in rows
                for record in row.get("observed_receipts", [])
                if record["kind"] == "writer"
            ).most_common()
        ],
        "actual_identities": [
            {
                "case_id": row["case_id"],
                "replicate": row["replicate"],
                "identity": row.get("identity"),
            }
            for row in rows
        ],
        "usage": details,
    }


def family_interval(differences):
    values = [statistics.mean(rows) for rows in differences.values()]
    if not values:
        return None, None
    mean = statistics.mean(values)
    if len(values) < 2:
        return mean, None
    rng = random.Random(51671)
    bootstrap = sorted(
        statistics.mean(rng.choices(values, k=len(values))) for _ in range(2000)
    )
    return mean, [bootstrap[50], bootstrap[1949]]


def paired(scores, matched, cases, first, second):
    table = {}
    for metric in METRICS:
        changes = defaultdict(list)
        for case_id, replicate in matched:
            a = scores[case_id, replicate, first].get(metric)
            b = scores[case_id, replicate, second].get(metric)
            if a and b and a[1] and b[1]:
                changes[cases[case_id]["family"]].append(b[0] / b[1] - a[0] / a[1])
        effect, interval = family_interval(changes)
        table[metric] = {
            "difference_second_minus_first": effect,
            "family_bootstrap_95_percent_interval": interval,
            "families": len(changes),
            "paired_outputs": sum(map(len, changes.values())),
            "family_differences": {
                key: statistics.mean(values) for key, values in sorted(changes.items())
            },
        }
    return table


def cohort(frozen, enrolled, runs, cases, subset, scores, ballots):
    keys = [key for key in enrolled if key[0] in subset]
    samples = sorted({key[:2] for key in keys})
    matched = [
        sample
        for sample in samples
        if ballots
        and all(all(sample + (arm,) in ballot for ballot in ballots) for arm in ARMS)
    ]
    evidence_mode = frozen.get("evidence_mode", "live")
    excluded = []
    if evidence_mode == "live":
        settings = frozen["selection"]["generation"]
        pair_limit = (
            settings.get("live", {}).get("window", {}).get("max_pair_seconds", 0)
        )
        admitted = []
        for sample in matched:
            rows = [runs[sample + (arm,)] for arm in ARMS]
            errors = {
                arm: row.get("evidence_error", "missing verified capture")
                for arm, row in zip(ARMS, rows, strict=True)
                if row.get("evidence_error") or not row.get("verified_window")
            }
            if not errors:
                windows = [row["verified_window"] for row in rows]
                gap = max(end for _, end in windows) - min(
                    start for start, _ in windows
                )
                if gap.total_seconds() <= pair_limit:
                    admitted.append(sample)
                    continue
                errors["comparison"] = (
                    "the three runs exceed the frozen matched time window"
                )
            excluded.append(
                {"case_id": sample[0], "replicate": sample[1], "reasons": errors}
            )
        matched = admitted
    comparable = set(matched)
    arms = {}
    for arm in ARMS:
        arm_keys = [key for key in keys if key[2] == arm]
        arms[arm] = {
            "operations": operational(runs, arm_keys, cases),
            "enrolled_cohort_available_verdicts": score_totals(scores, arm_keys),
            "comparable_cohort": score_totals(
                scores, [key for key in arm_keys if key[:2] in comparable]
            ),
        }
    enrolled_cases = [cases[case_id] for case_id, _ in samples]
    return {
        "eligible_per_arm": {
            "clean_outputs": sum(not case["dirty"] for case in enrolled_cases),
            "dirty_outputs": sum(case["dirty"] for case in enrolled_cases),
            "target_spans": sum(len(case["targets"]) for case in enrolled_cases),
            "protected_spans": sum(len(case["protected"]) for case in enrolled_cases),
        },
        "cases": len(subset),
        "families": len({cases[case_id]["family"] for case_id in subset}),
        "enrolled_comparisons": len(samples),
        "complete_comparisons": len(matched) if evidence_mode == "live" else 0,
        "diagnostic_complete_comparisons": len(matched)
        if evidence_mode == "fixture"
        else 0,
        "comparability_exclusions": excluded,
        "arms": arms,
        "paired_differences": {
            f"{second}_minus_{first}": paired(scores, matched, cases, first, second)
            for first, second in itertools.combinations(ARMS, 2)
        },
    }
